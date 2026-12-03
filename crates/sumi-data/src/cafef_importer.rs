use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use sumi_core::data::{
    DataLoadOptions, InvalidRowPolicy, OhlcEnvelopePolicy, load_ohlcv_csv_multi_symbol,
};
use tracing::info;

use crate::error::{DataError, Result};
use crate::storage::SqliteMarketStore;
use crate::types::{
    Adjustment, Interval, OhlcvBar, ResolvedSymbol, SeriesKey, SymbolKey,
    infer_vn_exchange_for_ticker, normalize_bars,
};

/// Configuration for [`CafeFImporter`].
#[derive(Debug, Clone)]
pub struct CafeFImportConfig {
    /// Multiplier applied to CafeF stock CSV prices (`SolieuGD` quotes are in thousands of VND,
    /// so `1000.0` normalizes them to raw VND matching TradingView `HOSE:*` / `HNX:*` / `UPCOM:*`).
    pub stock_price_multiplier: f64,
    /// Whether to also import `CafeF.SolieuGD.Raw*.csv` into `Adjustment::Unadjusted`.
    pub include_raw: bool,
    /// Target adjustment bucket for `CafeF.SolieuGD.Adjusted*.csv` (default: `Adjustment::Splits`).
    pub adjusted_bucket: Adjustment,
}

impl Default for CafeFImportConfig {
    fn default() -> Self {
        Self {
            stock_price_multiplier: 1_000.0,
            include_raw: true,
            adjusted_bucket: Adjustment::Splits,
        }
    }
}

/// Summary report returned after importing a CafeF CSV directory into [`SqliteMarketStore`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CafeFImportSummary {
    pub files_processed: Vec<String>,
    pub distinct_symbols: usize,
    pub total_series: usize,
    pub total_bars_written: usize,
    pub quarantined_rows: usize,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CafeFFileKind {
    Index,
    AdjustedStocks(Option<&'static str>),
    RawStocks(Option<&'static str>),
}

/// High-speed batch importer for official CafeF CSV archives (`CafeF.INDEX*.csv`,
/// `CafeF.SolieuGD.Adjusted*.csv`, `CafeF.SolieuGD.Raw*.csv`).
///
/// Reuses `sumi-core`'s single-pass RFC-4180 streaming parser with
/// `OhlcEnvelopePolicy::CafeFSplitAware` and `InvalidRowPolicy::QuarantineRow`, seeding
/// 471+ Vietnamese equities and benchmark indices into local SQLite storage in a few seconds.
pub struct CafeFImporter {
    config: CafeFImportConfig,
}

impl Default for CafeFImporter {
    fn default() -> Self {
        Self::new(CafeFImportConfig::default())
    }
}

impl CafeFImporter {
    #[must_use]
    pub const fn new(config: CafeFImportConfig) -> Self {
        Self { config }
    }

    /// Scans `dir` for CafeF CSV files and imports them atomically into `store`.
    pub fn import_dir(
        &self,
        dir: impl AsRef<Path>,
        store: &SqliteMarketStore,
    ) -> Result<CafeFImportSummary> {
        let dir_path = dir.as_ref();
        if !dir_path.is_dir() {
            return Err(DataError::Import(format!(
                "CafeF directory does not exist or is not a directory: {}",
                dir_path.display()
            )));
        }

        let started = Instant::now();
        let mut discovered: Vec<(CafeFFileKind, PathBuf)> = Vec::new();

        for entry in std::fs::read_dir(dir_path)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if let Some(kind) = classify_cafef_filename(name) {
                if matches!(kind, CafeFFileKind::RawStocks(_)) && !self.config.include_raw {
                    continue;
                }
                discovered.push((kind, path));
            }
        }

        discovered.sort_by(|a, b| {
            let prio = |k: CafeFFileKind| match k {
                CafeFFileKind::RawStocks(_) => 0_u8,
                CafeFFileKind::Index => 1_u8,
                CafeFFileKind::AdjustedStocks(_) => 2_u8,
            };
            prio(a.0).cmp(&prio(b.0)).then_with(|| a.1.cmp(&b.1))
        });
        if discovered.is_empty() {
            return Err(DataError::Import(format!(
                "no CafeF CSV files (CafeF.INDEX*.csv / CafeF.SolieuGD.*.csv / CafeF.HSX|HNX|UPCOM*.csv) found in {}",
                dir_path.display()
            )));
        }

        let mut files_processed = Vec::with_capacity(discovered.len());
        let mut seen_symbols: HashSet<String> = HashSet::new();
        let mut total_series = 0_usize;
        let mut total_bars_written = 0_usize;
        let mut quarantined_rows = 0_usize;

        for (kind, path) in discovered {
            let file_label = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown.csv")
                .to_owned();
            let (is_index, explicit_ex, adjustment, price_multiplier, source_tag) = match kind {
                CafeFFileKind::Index => (true, None, Adjustment::Splits, 1.0, "cafef_index"),
                CafeFFileKind::AdjustedStocks(ex) => (
                    false,
                    ex,
                    self.config.adjusted_bucket,
                    self.config.stock_price_multiplier,
                    "cafef_adjusted",
                ),
                CafeFFileKind::RawStocks(ex) => (
                    false,
                    ex,
                    Adjustment::Unadjusted,
                    self.config.stock_price_multiplier,
                    "cafef_raw",
                ),
            };

            let csv_text = std::fs::read_to_string(&path)?;
            let opts = DataLoadOptions {
                envelope_policy: OhlcEnvelopePolicy::CafeFSplitAware,
                invalid_row_policy: InvalidRowPolicy::QuarantineRow,
                price_multiplier,
                ..DataLoadOptions::default()
            };

            let reports = load_ohlcv_csv_multi_symbol(&csv_text, &opts).map_err(|e| {
                DataError::Import(format!("failed parsing CafeF file '{file_label}': {e:?}"))
            })?;

            let mut series_batches: Vec<(SeriesKey, Vec<OhlcvBar>, String)> =
                Vec::with_capacity(reports.len());
            let mut symbol_metas: Vec<ResolvedSymbol> = Vec::with_capacity(reports.len());

            for rep in reports {
                quarantined_rows = quarantined_rows.saturating_add(rep.quarantined_row_count);
                if rep.candles.is_empty() {
                    continue;
                }
                let raw_sym = normalize_cafef_ticker(&rep.symbol, is_index);
                if !is_index && is_vn_covered_warrant_ticker(&raw_sym) {
                    continue;
                }
                let exchange =
                    explicit_ex.unwrap_or_else(|| infer_vn_exchange_for_ticker(&raw_sym, is_index));
                let Ok(sym_key) = SymbolKey::new(exchange, &raw_sym) else {
                    continue;
                };

                let mut raw_bars: Vec<OhlcvBar> = Vec::with_capacity(rep.candles.len());
                for candle in &rep.candles {
                    let bar = OhlcvBar::from_core_candle(candle);
                    // Vietnamese exchanges (`HOSE`, `HNX`, `UPCOM`) never trade on Saturdays or Sundays;
                    // quarantine weekend bars (e.g. inverted DD/MM rows in CafeF INDEX CSVs — BUG-001!).
                    if is_vn_weekend_timestamp_ms(bar.timestamp) {
                        quarantined_rows = quarantined_rows.saturating_add(1);
                        continue;
                    }
                    raw_bars.push(bar);
                }
                let bars = normalize_bars(raw_bars);
                if bars.is_empty() {
                    continue;
                }

                seen_symbols.insert(sym_key.ticker());
                let series_key = SeriesKey::new(&sym_key, Interval::D1, adjustment);
                series_batches.push((series_key, bars, source_tag.to_owned()));
                symbol_metas.push(ResolvedSymbol::from_cafef_vn_ticker(
                    &sym_key.exchange,
                    &sym_key.symbol,
                    is_index,
                ));
            }

            let written =
                store.bulk_import_series_and_symbols(&series_batches, &symbol_metas, true)?;

            total_series = total_series.saturating_add(series_batches.len());
            total_bars_written = total_bars_written.saturating_add(written);
            files_processed.push(file_label.clone());

            info!(
                file = %file_label,
                series = series_batches.len(),
                bars = written,
                "imported CafeF archive into SQLite cache"
            );
        }

        Ok(CafeFImportSummary {
            files_processed,
            distinct_symbols: seen_symbols.len(),
            total_series,
            total_bars_written,
            quarantined_rows,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }

    /// Imports strictly `CafeF.SolieuGD.Raw*.csv` files into `Adjustment::Unadjusted` without
    /// re-parsing or overwriting already-imported `Splits` / `Index` tables.
    pub fn import_raw_only_dir(
        &self,
        dir: impl AsRef<Path>,
        store: &SqliteMarketStore,
    ) -> Result<Option<CafeFImportSummary>> {
        let dir_path = dir.as_ref();
        if !dir_path.is_dir() {
            return Ok(None);
        }
        let started = Instant::now();
        let mut raw_files: Vec<(Option<&'static str>, PathBuf)> = Vec::new();
        for entry in std::fs::read_dir(dir_path)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && let Some(CafeFFileKind::RawStocks(ex)) = classify_cafef_filename(name)
            {
                raw_files.push((ex, path));
            }
        }
        raw_files.sort_by(|a, b| a.1.cmp(&b.1));
        if raw_files.is_empty() {
            return Ok(None);
        }

        let mut files_processed = Vec::with_capacity(raw_files.len());
        let mut seen_symbols: HashSet<String> = HashSet::new();
        let mut total_series = 0_usize;
        let mut total_bars_written = 0_usize;
        let mut quarantined_rows = 0_usize;

        for (explicit_ex, path) in raw_files {
            let file_label = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("CafeF.SolieuGD.Raw.csv")
                .to_owned();
            let csv_text = std::fs::read_to_string(&path)?;
            let opts = DataLoadOptions {
                envelope_policy: OhlcEnvelopePolicy::CafeFSplitAware,
                invalid_row_policy: InvalidRowPolicy::QuarantineRow,
                price_multiplier: self.config.stock_price_multiplier,
                ..DataLoadOptions::default()
            };
            let reports = load_ohlcv_csv_multi_symbol(&csv_text, &opts).map_err(|e| {
                DataError::Import(format!(
                    "failed parsing CafeF Raw file '{file_label}': {e:?}"
                ))
            })?;

            let mut series_batches: Vec<(SeriesKey, Vec<OhlcvBar>, String)> =
                Vec::with_capacity(reports.len());
            let mut symbol_metas: Vec<ResolvedSymbol> = Vec::with_capacity(reports.len());

            for rep in reports {
                quarantined_rows = quarantined_rows.saturating_add(rep.quarantined_row_count);
                if rep.candles.is_empty() {
                    continue;
                }
                let raw_sym = normalize_cafef_ticker(&rep.symbol, false);
                if is_vn_covered_warrant_ticker(&raw_sym) {
                    continue;
                }
                let exchange =
                    explicit_ex.unwrap_or_else(|| infer_vn_exchange_for_ticker(&raw_sym, false));
                let Ok(sym_key) = SymbolKey::new(exchange, &raw_sym) else {
                    continue;
                };
                let mut raw_bars: Vec<OhlcvBar> = Vec::with_capacity(rep.candles.len());
                for candle in &rep.candles {
                    let bar = OhlcvBar::from_core_candle(candle);
                    if is_vn_weekend_timestamp_ms(bar.timestamp) {
                        quarantined_rows = quarantined_rows.saturating_add(1);
                        continue;
                    }
                    raw_bars.push(bar);
                }
                let bars = normalize_bars(raw_bars);
                if bars.is_empty() {
                    continue;
                }
                seen_symbols.insert(sym_key.ticker());
                let series_key = SeriesKey::new(&sym_key, Interval::D1, Adjustment::Unadjusted);
                series_batches.push((series_key, bars, "cafef_raw".to_owned()));
                symbol_metas.push(ResolvedSymbol::from_cafef_vn_ticker(
                    &sym_key.exchange,
                    &sym_key.symbol,
                    false,
                ));
            }

            let written =
                store.bulk_import_series_and_symbols(&series_batches, &symbol_metas, true)?;
            total_series = total_series.saturating_add(series_batches.len());
            total_bars_written = total_bars_written.saturating_add(written);
            files_processed.push(file_label.clone());
            info!(
                file = %file_label,
                series = series_batches.len(),
                bars = written,
                "backfilled CafeF Raw (Adjustment::Unadjusted) archive into SQLite cache"
            );
        }

        Ok(Some(CafeFImportSummary {
            files_processed,
            distinct_symbols: seen_symbols.len(),
            total_series,
            total_bars_written,
            quarantined_rows,
            elapsed_ms: started.elapsed().as_millis() as u64,
        }))
    }

    /// Ensures `store` contains at least `min_series` `Adjustment::Unadjusted` (`CafeF Raw`) series;
    /// if fewer exist, automatically backfills from `CafeF.SolieuGD.Raw*.csv` inside `dir`.
    pub fn ensure_raw_unadjusted_in_store(
        &self,
        dir: impl AsRef<Path>,
        store: &SqliteMarketStore,
        min_series: usize,
    ) -> Result<Option<CafeFImportSummary>> {
        if store.count_series_by_adjustment(Adjustment::Unadjusted)? >= min_series {
            return Ok(None);
        }
        self.import_raw_only_dir(dir, store)
    }
}

/// Automatically backfills missing `Adjustment::Unadjusted` (`CafeF.SolieuGD.Raw*.csv`) series into a
/// full market store (`total_symbols >= 50` and `unadjusted_series < 50`) when a local CafeF raw archive
/// directory is available (`SUMI_SEED_DIR`, current working tree, or workspace `data/raw/cafef`).
///
/// Small synthetic/unit-test SQLite stores (`total_symbols < 50`) return `None` immediately (`0ms`).
pub fn maybe_auto_backfill_workspace_cafef_raw(
    store: &SqliteMarketStore,
) -> Option<CafeFImportSummary> {
    let sym_cnt = store.stats().map(|s| s.total_symbols).unwrap_or(0);
    if sym_cnt < 50 {
        return None;
    }
    if store
        .count_series_by_adjustment(Adjustment::Unadjusted)
        .unwrap_or(0)
        >= 50
    {
        return None;
    }

    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(explicit) = std::env::var("SUMI_SEED_DIR")
        && !explicit.trim().is_empty()
    {
        roots.push(PathBuf::from(explicit.trim()));
    }
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors().take(4) {
            let p = anc.to_path_buf();
            if !roots.contains(&p) {
                roots.push(p);
            }
        }
    }
    if let Some(ws_root) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .filter(|p| p.is_dir())
    {
        let p = ws_root.to_path_buf();
        if !roots.contains(&p) {
            roots.push(p);
        }
    }

    let importer = CafeFImporter::default();
    for root in roots {
        for rel in ["data/raw/cafef", "cafef", ""] {
            let cand = if rel.is_empty() {
                root.clone()
            } else {
                root.join(rel)
            };
            if let Ok(Some(summary)) = importer.ensure_raw_unadjusted_in_store(&cand, store, 50) {
                return Some(summary);
            }
        }
    }
    None
}

fn classify_cafef_filename(name: &str) -> Option<CafeFFileKind> {
    let upper = name.to_ascii_uppercase();
    if !upper.ends_with(".CSV") {
        return None;
    }
    if upper.contains("CAFEF.INDEX") {
        Some(CafeFFileKind::Index)
    } else if upper.contains("CAFEF.RAW_HSX") || upper.contains("CAFEF.RAW_HOSE") {
        Some(CafeFFileKind::RawStocks(Some("HOSE")))
    } else if upper.contains("CAFEF.RAW_HNX") {
        Some(CafeFFileKind::RawStocks(Some("HNX")))
    } else if upper.contains("CAFEF.RAW_UPCOM") {
        Some(CafeFFileKind::RawStocks(Some("UPCOM")))
    } else if upper.contains("CAFEF.HSX") || upper.contains("CAFEF.HOSE") {
        Some(CafeFFileKind::AdjustedStocks(Some("HOSE")))
    } else if upper.contains("CAFEF.HNX") {
        Some(CafeFFileKind::AdjustedStocks(Some("HNX")))
    } else if upper.contains("CAFEF.UPCOM") {
        Some(CafeFFileKind::AdjustedStocks(Some("UPCOM")))
    } else if upper.contains("CAFEF.SOLIEUGD.ADJUSTED")
        || (upper.contains("SOLIEUGD") && upper.contains("ADJ"))
    {
        Some(CafeFFileKind::AdjustedStocks(None))
    } else if upper.contains("CAFEF.SOLIEUGD.RAW")
        || (upper.contains("SOLIEUGD") && upper.contains("RAW"))
    {
        Some(CafeFFileKind::RawStocks(None))
    } else {
        None
    }
}

/// Filters out 8-character Vietnam Covered Warrants (`CACB2515`, `CFPT2601`, etc.) so equity
/// scanners and Point-in-Time market breadth / 9-Ball universes stay 100% stock-pure.
#[inline]
#[must_use]
pub fn is_vn_covered_warrant_ticker(symbol: &str) -> bool {
    let bytes = symbol.trim().as_bytes();
    bytes.len() == 8
        && (bytes[0] == b'C' || bytes[0] == b'c')
        && bytes[1..4].iter().all(u8::is_ascii_alphabetic)
        && bytes[4..8].iter().all(u8::is_ascii_digit)
}

/// Filters out domestic Vietnam ETFs and closed-end fund certificates (`E1VFVN30`, `FUEVFVND`,
/// `FUESSVFL`, `FUEMAV30`, `FUEDCMID`, `FUEVN100`, `FUCTVGF*`, `FUCVREIT`, `VFMVF*`) so corporate
/// cash-equity universes and `AutonomousTraderSim` remain 100% pure equities.
#[inline]
#[must_use]
pub fn is_vn_etf_or_fund_ticker(symbol: &str) -> bool {
    let sym = symbol
        .trim()
        .rsplit_once(':')
        .map_or(symbol.trim(), |(_, s)| s.trim())
        .to_ascii_uppercase();
    sym == "E1VFVN30"
        || sym.starts_with("FUE")
        || sym.starts_with("FUC")
        || sym.starts_with("VFMVF")
        || matches!(sym.as_str(), "MAFPF1" | "PRUBF1" | "BF1")
}

fn is_vn_weekend_timestamp_ms(timestamp_ms: i64) -> bool {
    // 1970-01-01 (day 0) was Thursday (weekday = 3 in Mon=0..Sun=6); ICT = UTC+7.
    let ict_epoch_days = (timestamp_ms.div_euclid(1_000) + 7 * 3_600).div_euclid(86_400);
    (ict_epoch_days + 3).rem_euclid(7) >= 5
}

fn normalize_cafef_ticker(raw: &str, is_index: bool) -> String {
    let upper = raw.trim().to_ascii_uppercase();
    if is_index {
        match upper.as_str() {
            "HNX-INDEX" | "HNXINDEX" => return "HNXINDEX".to_owned(),
            "VN-INDEX" | "VNINDEX" => return "VNINDEX".to_owned(),
            "UPCOM-INDEX" | "UPCOMINDEX" => return "UPCOMINDEX".to_owned(),
            _ => {}
        }
    }
    upper
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::BarQueryMode;

    #[test]
    fn cafef_importer_ingests_index_and_adjusted_stocks_normalized_to_vnd() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("CafeF.INDEX.Upto06112026.csv"),
            "<Ticker>,<DTYYYYMMDD>,<Open>,<High>,<Low>,<Close>,<Volume>\n\
             VNINDEX,20261106,1713.46,1734.42,1713.46,1725.36,785347700\n\
             VNINDEX,20261105,1745.03,1753.15,1736.26,1740.73,742461800\n\
             HNX-INDEX,20261106,255.03,256.81,252.97,256.73,69064001\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("CafeF.SolieuGD.Adjusted.Upto06112026.csv"),
            "<Ticker>,<DTYYYYMMDD>,<Open>,<High>,<Low>,<Close>,<Volume>\n\
             FPT,20261106,51.4,51.8,50.8,50.8,12162200\n\
             FPT,20261105,54.5,54.6,52.8,52.9,8006200\n\
             SHS,20261106,14.2,14.5,14.0,14.4,5000000\n\
             ACV,20261106,110.0,112.0,109.0,111.5,250000\n",
        )
        .unwrap();

        let store = SqliteMarketStore::open_in_memory().unwrap();
        let importer = CafeFImporter::default();
        let summary = importer.import_dir(dir.path(), &store).unwrap();

        assert_eq!(summary.files_processed.len(), 2);
        assert_eq!(summary.distinct_symbols, 5);
        assert_eq!(summary.total_bars_written, 7);

        // FPT mapped to HOSE and normalized from thousand VND (50.8) -> raw VND (50,800).
        let fpt_key = SeriesKey::new(
            &SymbolKey::new("HOSE", "FPT").unwrap(),
            Interval::D1,
            Adjustment::Splits,
        );
        let fpt_page = store.query_bars(&fpt_key, BarQueryMode::Init, 10).unwrap();
        assert_eq!(fpt_page.bars.len(), 2);
        assert!((fpt_page.bars[1].close - 50_800.0).abs() < 1e-6);
        assert!((fpt_page.bars[1].turnover - 50_800.0 * 12_162_200.0).abs() < 1.0);
        // Timestamp must be Unix milliseconds (2026-11-06 00:00:00 UTC > 1.79e12 ms).
        assert!(fpt_page.bars[1].timestamp > 1_700_000_000_000);

        // VNINDEX stays in index points (not multiplied by 1,000).
        let vni_key = SeriesKey::new(
            &SymbolKey::new("HOSE", "VNINDEX").unwrap(),
            Interval::D1,
            Adjustment::Splits,
        );
        let vni_page = store.query_bars(&vni_key, BarQueryMode::Init, 10).unwrap();
        assert_eq!(vni_page.bars.len(), 2);
        assert!((vni_page.bars[1].close - 1725.36).abs() < 1e-6);

        // SHS mapped to HNX (±10%) and ACV mapped to UPCOM (±15%).
        let (shs_meta, _) = store
            .get_symbol(&SymbolKey::new("HNX", "SHS").unwrap())
            .unwrap()
            .expect("SHS resolved offline");
        assert_eq!(shs_meta.vn_price_band.unwrap().label, "±10%");

        let (acv_meta, _) = store
            .get_symbol(&SymbolKey::new("UPCOM", "ACV").unwrap())
            .unwrap()
            .expect("ACV resolved offline");
        assert_eq!(acv_meta.vn_price_band.unwrap().label, "±15%");
    }

    #[test]
    fn ensure_raw_unadjusted_backfills_raw_when_only_adjusted_present() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("CafeF.SolieuGD.Adjusted.Upto06112026.csv"),
            "<Ticker>,<DTYYYYMMDD>,<Open>,<High>,<Low>,<Close>,<Volume>\n\
             MST,20221104,4.2,4.4,4.1,4.3,1500000\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("CafeF.SolieuGD.Raw.Upto06112026.csv"),
            "<Ticker>,<DTYYYYMMDD>,<Open>,<High>,<Low>,<Close>,<Volume>\n\
             MST,20221104,8.4,8.8,8.2,8.6,750000\n",
        )
        .unwrap();

        let store = SqliteMarketStore::open_in_memory().unwrap();
        // Simulate legacy import where `include_raw` was false
        let legacy_importer = CafeFImporter::new(CafeFImportConfig {
            include_raw: false,
            ..CafeFImportConfig::default()
        });
        legacy_importer.import_dir(dir.path(), &store).unwrap();
        assert_eq!(
            store
                .count_series_by_adjustment(Adjustment::Unadjusted)
                .unwrap(),
            0
        );

        // Now run `ensure_raw_unadjusted_in_store` -> must backfill `CafeF.SolieuGD.Raw`
        let importer = CafeFImporter::default();
        let backfilled = importer
            .ensure_raw_unadjusted_in_store(dir.path(), &store, 1)
            .unwrap()
            .expect("raw series backfilled");
        assert_eq!(backfilled.total_series, 1);
        assert_eq!(
            store
                .count_series_by_adjustment(Adjustment::Unadjusted)
                .unwrap(),
            1
        );

        // Second invocation is an instant idempotent no-op
        assert!(
            importer
                .ensure_raw_unadjusted_in_store(dir.path(), &store, 1)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn cafef_importer_ingests_per_exchange_files_and_filters_covered_warrants() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("CafeF.HSX.Upto01122026.csv"),
            "<Ticker>,<DTYYYYMMDD>,<Open>,<High>,<Low>,<Close>,<Volume>\n\
             HPG,20100104,1.20,1.25,1.18,1.23,2500000\n\
             CFPT2601,20261201,1.50,1.60,1.40,1.55,500000\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("CafeF.RAW_HSX.Upto01122026.csv"),
            "<Ticker>,<DTYYYYMMDD>,<Open>,<High>,<Low>,<Close>,<Volume>\n\
             HPG,20100104,38.0,39.5,37.5,39.0,2500000\n\
             CFPT2601,20261201,1.50,1.60,1.40,1.55,500000\n",
        )
        .unwrap();

        let store = SqliteMarketStore::open_in_memory().unwrap();
        let summary = CafeFImporter::default()
            .import_dir(dir.path(), &store)
            .unwrap();
        assert_eq!(summary.distinct_symbols, 1);
        assert!(
            store
                .get_symbol(&SymbolKey::new("HOSE", "CFPT2601").unwrap())
                .unwrap()
                .is_none(),
            "Covered warrant CFPT2601 must be filtered out"
        );
        let raw_hpg = store
            .query_bars(
                &SeriesKey::new(
                    &SymbolKey::new("HOSE", "HPG").unwrap(),
                    Interval::D1,
                    Adjustment::Unadjusted,
                ),
                BarQueryMode::Init,
                10,
            )
            .unwrap();
        assert_eq!(raw_hpg.bars.len(), 1);
        assert!((raw_hpg.bars[0].close - 39_000.0).abs() < 1e-6);
    }
}
