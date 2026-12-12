use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use sumi_core::backtest::PitFundamentalObs;
use sumi_core::data::days_from_civil;
use sumi_core::model::Candle;
use sumi_data::{
    Adjustment, Interval, OhlcvBar, ResolvedSymbol, cafef_importer,
    open_sqlite_readonly_zero_mutation, sumi_data_dir,
};

use crate::error::{LabError, LabResult};

/// Hard statutory sealed holdout boundary for Vietnam Cash Equities: `2025-01-01T00:00:00Z` (`1_735_689_600_000` ms).
pub const SEALED_EQUITY_HOLDOUT_START_MS: i64 = 1_735_689_600_000;

/// Minimum calendar holdout span (`180` days) for `15m / 1H / 4H / 1D` derivatives when series span permits.
const MIN_DERIVATIVES_HOLDOUT_DAYS_MS: i64 = 180 * 86_400_000;

/// Resolves default `sumi_market.db` path (`explicit --db` > `SUMI_MARKET_DB` > primary `sumi_data_dir()/sumi_market.db` (`~/.local/share/sumi/sumi_market.db`) > workspace `sumi/data/cache/sumi_market.db`).
#[must_use]
pub fn resolve_market_db_path(explicit: Option<&Path>) -> PathBuf {
    if let Some(p) = explicit {
        return p.to_path_buf();
    }
    if let Ok(env_p) = std::env::var("SUMI_MARKET_DB") {
        let trimmed = env_p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let primary = sumi_data_dir().join("sumi_market.db");
    if primary.is_file() || std::env::var_os("SUMI_DATA_DIR").is_some() {
        return primary;
    }
    let ws_cache = PathBuf::from("/Users/mizuhara/workspace/sumi/data/cache/sumi_market.db");
    if ws_cache.is_file() {
        return ws_cache;
    }
    primary
}

/// Parses `"YYYY-MM-DD"` into UTC start-of-day milliseconds (`00:00:00.000Z`).
pub fn parse_ymd_start_ms(ymd: &str) -> LabResult<i64> {
    let (y, m, d) = parse_ymd_tuple(ymd)?;
    Ok(days_from_civil(y, m, d) * 86_400_000)
}

/// Parses `"YYYY-MM-DD"` into UTC end-of-day inclusive milliseconds (`23:59:59.999Z`).
pub fn parse_ymd_end_inclusive_ms(ymd: &str) -> LabResult<i64> {
    let (y, m, d) = parse_ymd_tuple(ymd)?;
    Ok(days_from_civil(y, m, d) * 86_400_000 + 86_399_999)
}

/// Parses `"YYYY-MM-DD"` into `(year, month, day)`.
pub fn parse_ymd_tuple(ymd: &str) -> LabResult<(i32, u32, u32)> {
    let parts: Vec<&str> = ymd.trim().split('-').collect();
    if parts.len() != 3 {
        return Err(LabError::InvalidSpec(format!(
            "invalid YYYY-MM-DD date `{ymd}`"
        )));
    }
    let y: i32 = parts[0]
        .parse()
        .map_err(|_| LabError::InvalidSpec(format!("invalid year in `{ymd}`")))?;
    let m: u32 = parts[1]
        .parse()
        .map_err(|_| LabError::InvalidSpec(format!("invalid month in `{ymd}`")))?;
    let d: u32 = parts[2]
        .parse()
        .map_err(|_| LabError::InvalidSpec(format!("invalid day in `{ymd}`")))?;
    if !(1990..=2100).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return Err(LabError::InvalidSpec(format!(
            "out-of-range YYYY-MM-DD date `{ymd}`"
        )));
    }
    Ok((y, m, d))
}

mod private {
    pub trait SealedAccess {}
}

/// Type-level capability sealing Holdout access at compile time.
pub trait VaultAccess: private::SealedAccess {
    /// Strict upper timestamp bound (`timestamp_ms < cutoff_ms`) enforced directly in SQLite `WHERE` clauses.
    /// `None` is ONLY possible for [`holdout_seal::UnsealHoldout`] after burning a ledger receipt.
    fn sql_exclusive_upper_ms(&self) -> Option<i64>;
    fn holdout_start_ms(&self) -> i64;
}

/// Discovery-only capability token (`run`, `ablate`): physically blocks reading `timestamp_ms >= holdout_start_ms` in SQL.
#[derive(Debug, Clone, Copy)]
pub struct DiscoveryOnly {
    holdout_start_ms: i64,
}

impl private::SealedAccess for DiscoveryOnly {}

impl VaultAccess for DiscoveryOnly {
    #[inline]
    fn sql_exclusive_upper_ms(&self) -> Option<i64> {
        Some(self.holdout_start_ms)
    }

    #[inline]
    fn holdout_start_ms(&self) -> i64 {
        self.holdout_start_ms
    }
}

/// Isolated submodule holding the sole constructor for [`holdout_seal::UnsealHoldout`].
pub mod holdout_seal {
    use std::path::Path;

    use crate::error::{LabError, LabResult};
    use crate::ledger::{LedgerEventKind, NewLedgerEvent, ResearchLedger};

    use super::{LabDataVault, VaultAccess, open_sqlite_readonly_zero_mutation, private};

    /// One-shot `Burn-on-Read` capability token minted ONLY after `fsync`-ing `holdout_unsealed` to `research_ledger.jsonl`.
    #[derive(Debug, Clone)]
    pub struct UnsealHoldout {
        holdout_start_ms: i64,
        receipt_sha256: String,
        contaminated_holdout: bool,
    }

    impl UnsealHoldout {
        #[must_use]
        pub fn receipt_sha256(&self) -> &str {
            &self.receipt_sha256
        }

        #[must_use]
        pub const fn contaminated_holdout(&self) -> bool {
            self.contaminated_holdout
        }
    }

    impl private::SealedAccess for UnsealHoldout {}

    impl VaultAccess for UnsealHoldout {
        #[inline]
        fn sql_exclusive_upper_ms(&self) -> Option<i64> {
            None
        }

        #[inline]
        fn holdout_start_ms(&self) -> i64 {
            self.holdout_start_ms
        }
    }

    /// Mints [`LabDataVault<UnsealHoldout>`] strictly after:
    /// 1. Verifying `(lineage_id, candidate_sha256)` has `PassedPreHoldout` (Gates `0..6`) in `research_ledger.jsonl`,
    /// 2. Checking whether `lineage_id` was ever burned before (`Err(HoldoutAlreadyBurned)` unless `allow_contaminated_rerun`),
    /// 3. Writing and `fsync`-ing `event_kind = "holdout_unsealed"` into `research_ledger.jsonl` **BEFORE** opening/reading SQLite!
    pub fn unseal_holdout_with_burn_on_read(
        ledger: &mut ResearchLedger,
        db_path: &Path,
        lineage_id: &str,
        candidate_sha256: &str,
        holdout_start_ms: i64,
        allow_contaminated_rerun: bool,
    ) -> LabResult<LabDataVault<UnsealHoldout>> {
        let pre_entry = ledger
            .find_passed_pre_holdout(lineage_id, candidate_sha256)
            .cloned()
            .ok_or_else(|| LabError::PreHoldoutNotPassed {
                lineage_id: lineage_id.to_owned(),
                candidate_sha256: candidate_sha256.to_owned(),
            })?;

        let mut contaminated_holdout = false;
        if let Some(prior_burn) = ledger.find_first_holdout_burn(lineage_id) {
            if !allow_contaminated_rerun {
                return Err(LabError::HoldoutAlreadyBurned {
                    lineage_id: lineage_id.to_owned(),
                    first_burned_at: prior_burn.payload.timestamp_utc.clone(),
                    receipt_sha256: prior_burn.entry_sha256.clone(),
                });
            }
            contaminated_holdout = true;
        }

        let note = if contaminated_holdout {
            format!(
                "CONTAMINATED RERUN (--allow-contaminated-rerun) trên Holdout cho ứng viên {candidate_sha256}; gói xuất ra bị khóa thăng cấp vĩnh viễn."
            )
        } else {
            format!(
                "Burn-on-Read lần đầu hợp lệ tập Sealed Holdout (từ ms={holdout_start_ms}) cho ứng viên {candidate_sha256}."
            )
        };

        // CRITICAL INVARIANT: Append and `fsync` burn receipt BEFORE opening/executing any SQLite holdout query!
        let burn_receipt = ledger.append_and_fsync(NewLedgerEvent {
            event_kind: LedgerEventKind::HoldoutUnsealed,
            lineage_id: lineage_id.to_owned(),
            family_slug: pre_entry.payload.family_slug,
            spec_sha256: pre_entry.payload.spec_sha256,
            dataset_sha256: pre_entry.payload.dataset_sha256,
            candidate_sha256: Some(candidate_sha256.to_owned()),
            batch_trials: 0,
            status: if contaminated_holdout {
                "holdout_unsealed_contaminated".to_owned()
            } else {
                "holdout_unsealed".to_owned()
            },
            failed_gate: None,
            contaminated_holdout,
            fox_postmortem_note: note,
            metrics_summary: None,
        })?;

        let conn = open_sqlite_readonly_zero_mutation(db_path, 3_000)?;
        Ok(LabDataVault {
            conn,
            db_path: db_path.to_path_buf(),
            access: UnsealHoldout {
                holdout_start_ms,
                receipt_sha256: burn_receipt.entry_sha256,
                contaminated_holdout,
            },
        })
    }
}

#[derive(Debug, Clone)]
pub struct EquitySymbolBars {
    pub ticker: String,
    pub exchange: String,
    pub symbol: String,
    pub venue_limit_pct: f64,
    pub adjusted_candles: Vec<Candle>,
    pub raw_unadjusted_candles: Vec<Candle>,
    pub pit_fundamentals: Vec<PitFundamentalObs>,
}

#[derive(Debug, Clone)]
pub struct VnCashVaultDataset {
    pub db_path: PathBuf,
    pub holdout_start_ms: i64,
    pub vnindex_candles: Vec<Candle>,
    pub symbols: Vec<EquitySymbolBars>,
    pub dataset_sha256: String,
}

#[derive(Debug, Clone)]
pub struct DerivativesVaultDataset {
    pub db_path: PathBuf,
    pub symbol: String,
    pub interval: Interval,
    pub holdout_start_ms: i64,
    pub candles: Vec<Candle>,
    pub dataset_sha256: String,
}

/// Zero-mutation read-only SQLite data vault (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`).
pub struct LabDataVault<A: VaultAccess> {
    conn: Connection,
    db_path: PathBuf,
    access: A,
}

impl LabDataVault<DiscoveryOnly> {
    /// Opens `sumi_market.db` in `DiscoveryOnly` mode for Vietnam Cash Equities (`timestamp_ms < min(spec_holdout_ms, 2025-01-01)`).
    pub fn open_cash_discovery(
        db_path: impl AsRef<Path>,
        spec_holdout_start_ms: Option<i64>,
    ) -> LabResult<Self> {
        let db_path = db_path.as_ref().to_path_buf();
        let conn = open_sqlite_readonly_zero_mutation(&db_path, 3_000)?;
        let holdout_start_ms = spec_holdout_start_ms.map_or(SEALED_EQUITY_HOLDOUT_START_MS, |ms| {
            ms.min(SEALED_EQUITY_HOLDOUT_START_MS)
        });
        Ok(Self {
            conn,
            db_path,
            access: DiscoveryOnly { holdout_start_ms },
        })
    }

    /// Opens `sumi_market.db` in `DiscoveryOnly` mode for `HNX:VN30F1!`, computing the dynamic `80% / 20%` (`>= 180d`) holdout cutoff.
    pub fn open_derivatives_discovery(
        db_path: impl AsRef<Path>,
        interval: Interval,
    ) -> LabResult<Self> {
        let db_path = db_path.as_ref().to_path_buf();
        let conn = open_sqlite_readonly_zero_mutation(&db_path, 3_000)?;
        let holdout_start_ms = compute_derivatives_holdout_start_ms(&conn, interval)?;
        Ok(Self {
            conn,
            db_path,
            access: DiscoveryOnly { holdout_start_ms },
        })
    }
}

/// Computes the dynamic `80%` discovery / `20%` sealed-holdout timestamp boundary for `HNX:VN30F1!` (`VN301!`).
pub fn compute_derivatives_holdout_start_ms(
    conn: &Connection,
    interval: Interval,
) -> LabResult<i64> {
    let iv = interval.as_str();
    let (min_opt, max_opt): (Option<i64>, Option<i64>) = conn.query_row(
        "SELECT MIN(timestamp_ms), MAX(timestamp_ms)
         FROM bars
         WHERE exchange = 'HNX'
           AND symbol IN ('VN30F1!', 'VN301!', 'VN30F1M')
           AND interval = ?1",
        params![iv],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (Some(min_ms), Some(max_ms)) = (min_opt, max_opt) else {
        return Ok(SEALED_EQUITY_HOLDOUT_START_MS);
    };
    let span = (max_ms - min_ms).max(0);
    if span == 0 {
        return Ok(max_ms);
    }
    let eighty_cut = min_ms + ((span as f64) * 0.80).round() as i64;
    if interval != Interval::M5 && span >= MIN_DERIVATIVES_HOLDOUT_DAYS_MS * 2 {
        Ok(eighty_cut.min(max_ms - MIN_DERIVATIVES_HOLDOUT_DAYS_MS))
    } else {
        Ok(eighty_cut)
    }
}

impl<A: VaultAccess> LabDataVault<A> {
    #[must_use]
    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    #[must_use]
    pub fn access(&self) -> &A {
        &self.access
    }

    #[must_use]
    pub fn holdout_start_ms(&self) -> i64 {
        self.access.holdout_start_ms()
    }

    /// Queries bars for `(exchange, symbol, interval, adjustment)` enforcing the type-level SQL `timestamp_ms < cutoff` lock.
    pub fn query_symbol_candles(
        &self,
        exchange: &str,
        symbol: &str,
        interval: Interval,
        adjustment: Adjustment,
    ) -> LabResult<Vec<Candle>> {
        let iv = interval.as_str();
        let adj = adjustment.as_str();
        let mut out = Vec::new();

        if let Some(upper_ms) = self.access.sql_exclusive_upper_ms() {
            let mut stmt = self.conn.prepare(
                "SELECT timestamp_ms, open, high, low, close, volume, turnover
                 FROM bars
                 WHERE exchange = ?1
                   AND symbol = ?2
                   AND interval = ?3
                   AND adjustment = ?4
                   AND timestamp_ms < ?5
                 ORDER BY timestamp_ms ASC",
            )?;
            let rows = stmt.query_map(params![exchange, symbol, iv, adj, upper_ms], |r| {
                Ok(OhlcvBar {
                    timestamp: r.get(0)?,
                    open: r.get(1)?,
                    high: r.get(2)?,
                    low: r.get(3)?,
                    close: r.get(4)?,
                    volume: r.get(5)?,
                    turnover: r.get(6)?,
                })
            })?;
            for r in rows {
                let bar = r?;
                out.push(bar.to_core_candle(interval));
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT timestamp_ms, open, high, low, close, volume, turnover
                 FROM bars
                 WHERE exchange = ?1
                   AND symbol = ?2
                   AND interval = ?3
                   AND adjustment = ?4
                 ORDER BY timestamp_ms ASC",
            )?;
            let rows = stmt.query_map(params![exchange, symbol, iv, adj], |r| {
                Ok(OhlcvBar {
                    timestamp: r.get(0)?,
                    open: r.get(1)?,
                    high: r.get(2)?,
                    low: r.get(3)?,
                    close: r.get(4)?,
                    volume: r.get(5)?,
                    turnover: r.get(6)?,
                })
            })?;
            for r in rows {
                let bar = r?;
                out.push(bar.to_core_candle(interval));
            }
        }
        Ok(out)
    }

    /// Loads the entire Vietnam Cash Equity universe (`HOSE`, `HNX`, `UPCOM`) + `HOSE:VNINDEX` + PIT BCTC
    /// strictly bounded by [`VaultAccess::sql_exclusive_upper_ms`].
    pub fn load_vn_cash_dataset(&self, interval: Interval) -> LabResult<VnCashVaultDataset> {
        let iv = interval.as_str();
        let upper_ms = self.access.sql_exclusive_upper_ms();

        // Bulk-load adjusted (`splits`) bars in a single sequential scan for high throughput on 440MB+ SQLite!
        let mut splits_map: BTreeMap<(String, String), Vec<Candle>> = BTreeMap::new();
        let mut raw_map: BTreeMap<(String, String), Vec<Candle>> = BTreeMap::new();

        if let Some(cut_ms) = upper_ms {
            let mut stmt = self.conn.prepare(
                "SELECT exchange, symbol, adjustment, timestamp_ms, open, high, low, close, volume, turnover
                 FROM bars
                 WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                   AND interval = ?1
                   AND adjustment IN ('splits', 'unadjusted', 'none')
                   AND timestamp_ms < ?2
                 ORDER BY exchange ASC, symbol ASC, adjustment ASC, timestamp_ms ASC",
            )?;
            let rows = stmt.query_map(params![iv, cut_ms], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    OhlcvBar {
                        timestamp: r.get(3)?,
                        open: r.get(4)?,
                        high: r.get(5)?,
                        low: r.get(6)?,
                        close: r.get(7)?,
                        volume: r.get(8)?,
                        turnover: r.get(9)?,
                    },
                ))
            })?;
            for row in rows {
                let (ex, sym, adj, bar) = row?;
                let candle = bar.to_core_candle(interval);
                if adj == "splits" {
                    splits_map.entry((ex, sym)).or_default().push(candle);
                } else {
                    raw_map.entry((ex, sym)).or_default().push(candle);
                }
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT exchange, symbol, adjustment, timestamp_ms, open, high, low, close, volume, turnover
                 FROM bars
                 WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                   AND interval = ?1
                   AND adjustment IN ('splits', 'unadjusted', 'none')
                 ORDER BY exchange ASC, symbol ASC, adjustment ASC, timestamp_ms ASC",
            )?;
            let rows = stmt.query_map(params![iv], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    OhlcvBar {
                        timestamp: r.get(3)?,
                        open: r.get(4)?,
                        high: r.get(5)?,
                        low: r.get(6)?,
                        close: r.get(7)?,
                        volume: r.get(8)?,
                        turnover: r.get(9)?,
                    },
                ))
            })?;
            for row in rows {
                let (ex, sym, adj, bar) = row?;
                let candle = bar.to_core_candle(interval);
                if adj == "splits" {
                    splits_map.entry((ex, sym)).or_default().push(candle);
                } else {
                    raw_map.entry((ex, sym)).or_default().push(candle);
                }
            }
        }

        let pit_map = self.load_pit_fundamentals_map()?;

        let vnindex_candles = splits_map
            .remove(&("HOSE".to_owned(), "VNINDEX".to_owned()))
            .or_else(|| raw_map.remove(&("HOSE".to_owned(), "VNINDEX".to_owned())))
            .unwrap_or_default();

        let mut hasher = Sha256::new();
        hash_candle_slice(&mut hasher, "HOSE:VNINDEX", &vnindex_candles);

        let mut symbols = Vec::with_capacity(splits_map.len());
        for ((exchange, symbol), adjusted_candles) in splits_map {
            if adjusted_candles.len() < 30
                || ResolvedSymbol::is_vn_market_index_symbol(&symbol)
                || cafef_importer::is_vn_covered_warrant_ticker(&symbol)
                || cafef_importer::is_vn_etf_or_fund_ticker(&symbol)
                || symbol.eq_ignore_ascii_case("VN30F1!")
                || symbol.eq_ignore_ascii_case("VN301!")
                || symbol.eq_ignore_ascii_case("VN30F2!")
                || symbol.eq_ignore_ascii_case("VN302!")
            {
                continue;
            }
            let raw_unadjusted_candles = raw_map
                .remove(&(exchange.clone(), symbol.clone()))
                .unwrap_or_default();
            let ticker = format!("{exchange}:{symbol}");
            let venue_limit_pct = match exchange.as_str() {
                "UPCOM" => 0.15,
                "HNX" => 0.10,
                _ => 0.07,
            };
            let pit_fundamentals = pit_map.get(&symbol).cloned().unwrap_or_default();
            hash_candle_slice(&mut hasher, &ticker, &adjusted_candles);
            symbols.push(EquitySymbolBars {
                ticker,
                exchange,
                symbol,
                venue_limit_pct,
                adjusted_candles,
                raw_unadjusted_candles,
                pit_fundamentals,
            });
        }

        let dataset_sha256 = hex::encode(hasher.finalize());
        Ok(VnCashVaultDataset {
            db_path: self.db_path.clone(),
            holdout_start_ms: self.access.holdout_start_ms(),
            vnindex_candles,
            symbols,
            dataset_sha256,
        })
    }

    /// Loads `HNX:VN30F1!` (`VN301!` / `VN30F1M` fallback) strictly bounded by [`VaultAccess::sql_exclusive_upper_ms`].
    pub fn load_derivatives_dataset(
        &self,
        interval: Interval,
    ) -> LabResult<DerivativesVaultDataset> {
        let mut candles = Vec::new();
        for alias in ["VN30F1!", "VN301!", "VN30F1M"] {
            let c = self.query_symbol_candles("HNX", alias, interval, Adjustment::Splits)?;
            if c.len() > candles.len() {
                candles = c;
            }
            if candles.is_empty() {
                let raw =
                    self.query_symbol_candles("HNX", alias, interval, Adjustment::Unadjusted)?;
                if raw.len() > candles.len() {
                    candles = raw;
                }
            }
        }
        let mut hasher = Sha256::new();
        hash_candle_slice(&mut hasher, "HNX:VN30F1!", &candles);
        Ok(DerivativesVaultDataset {
            db_path: self.db_path.clone(),
            symbol: "HNX:VN30F1!".to_owned(),
            interval,
            holdout_start_ms: self.access.holdout_start_ms(),
            candles,
            dataset_sha256: hex::encode(hasher.finalize()),
        })
    }

    fn load_pit_fundamentals_map(&self) -> LabResult<BTreeMap<String, Vec<PitFundamentalObs>>> {
        let table_name = if self
            .conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get::<_, bool>(0),
            )
            .unwrap_or(false)
        {
            "symbol_pit_quarterly_fundamentals"
        } else if self
            .conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'pit_quarterly_fundamentals'",
                [],
                |r| r.get::<_, bool>(0),
            )
            .unwrap_or(false)
        {
            "pit_quarterly_fundamentals"
        } else {
            return Ok(BTreeMap::new());
        };

        let mut map: BTreeMap<String, Vec<PitFundamentalObs>> = BTreeMap::new();
        if let Some(cut_ms) = self.access.sql_exclusive_upper_ms() {
            let sql = format!(
                "SELECT symbol, fiscal_year, fiscal_quarter, public_visible_ts_ms,
                        eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, dilution_pct
                 FROM {table_name}
                 WHERE public_visible_ts_ms < ?1
                 ORDER BY symbol ASC, fiscal_year ASC, fiscal_quarter ASC"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params![cut_ms], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    PitFundamentalObs {
                        fiscal_year: r.get(1)?,
                        fiscal_quarter: r.get::<_, i64>(2)?.clamp(1, 4) as u8,
                        public_visible_ts: r.get::<_, i64>(3)?.div_euclid(1_000),
                        eps_ttm: r.get(4)?,
                        eps_yoy_pct: r.get(5)?,
                        roe_pct: r.get(6)?,
                        net_profit_yoy_pct: r.get(7)?,
                        dilution_pct: r.get(8)?,
                    },
                ))
            })?;
            for row in rows {
                let (sym, obs) = row?;
                map.entry(sym.to_ascii_uppercase()).or_default().push(obs);
            }
        } else {
            let sql = format!(
                "SELECT symbol, fiscal_year, fiscal_quarter, public_visible_ts_ms,
                        eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, dilution_pct
                 FROM {table_name}
                 ORDER BY symbol ASC, fiscal_year ASC, fiscal_quarter ASC"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    PitFundamentalObs {
                        fiscal_year: r.get(1)?,
                        fiscal_quarter: r.get::<_, i64>(2)?.clamp(1, 4) as u8,
                        public_visible_ts: r.get::<_, i64>(3)?.div_euclid(1_000),
                        eps_ttm: r.get(4)?,
                        eps_yoy_pct: r.get(5)?,
                        roe_pct: r.get(6)?,
                        net_profit_yoy_pct: r.get(7)?,
                        dilution_pct: r.get(8)?,
                    },
                ))
            })?;
            for row in rows {
                let (sym, obs) = row?;
                map.entry(sym.to_ascii_uppercase()).or_default().push(obs);
            }
        }
        Ok(map)
    }
}

fn hash_candle_slice(hasher: &mut Sha256, label: &str, candles: &[Candle]) {
    hasher.update(label.as_bytes());
    hasher.update((candles.len() as u64).to_le_bytes());
    for c in candles {
        hasher.update(c.timestamp.to_le_bytes());
        hasher.update(c.open.to_bits().to_le_bytes());
        hasher.update(c.high.to_bits().to_le_bytes());
        hasher.update(c.low.to_bits().to_le_bytes());
        hasher.update(c.close.to_bits().to_le_bytes());
        hasher.update(c.volume.to_bits().to_le_bytes());
    }
}
