use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use chrono::{NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sumi_data::{
    Adjustment, Interval, MarketDataProvider, OhlcvBar, SeriesKey, SqliteMarketStore, SymbolKey,
    TradingViewConfig, TradingViewFeed, canonicalize_bar_timestamp_ms, normalize_bars,
};

use crate::error::{LabError, LabResult};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackfillIntervalResult {
    pub interval: String,
    pub fetched_or_parsed_bars: usize,
    pub stored_total_bars: usize,
    pub earliest_ms: Option<i64>,
    pub latest_ms: Option<i64>,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DerivativesBackfillReport {
    pub db_path: String,
    pub symbol: String,
    pub results: Vec<BackfillIntervalResult>,
}

pub fn parse_interval_token(raw: &str) -> LabResult<Interval> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "1D" | "D" | "D1" => Ok(Interval::D1),
        "4H" | "240" | "H4" => Ok(Interval::H4),
        "1H" | "60" | "H1" => Ok(Interval::H1),
        "30M" | "30" | "M30" => Ok(Interval::M30),
        "15M" | "15" | "M15" => Ok(Interval::M15),
        "5M" | "5" | "M5" => Ok(Interval::M5),
        "1M" | "1" | "M1" => Ok(Interval::M1),
        "1W" | "W" | "W1" => Ok(Interval::W1),
        other => Err(LabError::InvalidSpec(format!(
            "unsupported interval `{other}` (expected 1D,4H,1H,15m,5m)"
        ))),
    }
}

/// Executes `sumi-lab backfill-derivatives`:
/// - When `import_csv` is `Some(path)`, parses standard OHLCV CSV (`timestamp/datetime,open,high,low,close,volume`)
///   and normalizes bars into `sumi_market.db` under canonical `HNX:VN30F1!`.
/// - Otherwise queries `TradingViewFeed` (`HistoricalClient`, auto-mapping `HNX:VN30F1! <-> HNX:VN301!`)
///   across the requested intervals (`1D,4H,1H,15m,5m`).
pub fn run_backfill_derivatives(
    db_path: &Path,
    intervals: &[Interval],
    import_csv: Option<&Path>,
) -> LabResult<DerivativesBackfillReport> {
    let store = SqliteMarketStore::open(db_path)?;
    let sym = SymbolKey::new("HNX", "VN30F1!")?;

    let mut results = Vec::new();
    if let Some(csv_path) = import_csv {
        let target_iv = intervals.first().copied().unwrap_or(Interval::M15);
        let parsed = parse_ohlcv_csv(csv_path, target_iv)?;
        let count = parsed.len();
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            let key = SeriesKey::new(&sym, target_iv, adj);
            store.upsert_bars(&key, &parsed, "custom_csv", Some(true))?;
        }
        let meta = store.series_meta(&SeriesKey::new(&sym, target_iv, Adjustment::Splits))?;
        results.push(BackfillIntervalResult {
            interval: target_iv.as_str().to_owned(),
            fetched_or_parsed_bars: count,
            stored_total_bars: meta.as_ref().map_or(count, |m| m.bar_count),
            earliest_ms: meta.as_ref().map(|m| m.earliest_ms),
            latest_ms: meta.as_ref().map(|m| m.latest_ms),
            source: format!("csv:{}", csv_path.display()),
        });
    } else {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let feed = TradingViewFeed::new(TradingViewConfig::default());
        let eff_intervals = if intervals.is_empty() {
            vec![
                Interval::D1,
                Interval::H4,
                Interval::H1,
                Interval::M15,
                Interval::M5,
            ]
        } else {
            intervals.to_vec()
        };
        for iv in eff_intervals {
            // Request > 5,000 bars on every timeframe so `TradingViewFeed::fetch_history` always uses
            // paginated `HistoricalRequest::max_bars(...).allow_partial(true)` until TradingView emits
            // `EndOfHistory` / `BarLimit` / `NoMoreData` (`reached_start = true`) without truncating `15m` at 16,500.
            let req_bars = match iv {
                Interval::D1 => 6_000,
                Interval::H4 => 15_000,
                Interval::H1 => 20_000,
                Interval::M15 | Interval::M5 => 30_000,
                _ => 15_000,
            };
            let split_key = SeriesKey::new(&sym, iv, Adjustment::Splits);
            let out = rt.block_on(feed.fetch_history(&split_key, req_bars, None))?;
            if let Some(mut info) = out.symbol_info {
                info.exchange = sym.exchange.clone();
                info.symbol = sym.symbol.clone();
                info.ticker = sym.ticker();
                if !info.description.to_ascii_uppercase().contains("VN30F1M") {
                    info.description = if info.description.trim().is_empty() {
                        "VN30 Index Futures (VN30F1M)".to_owned()
                    } else {
                        format!("{} (VN30F1M)", info.description.trim())
                    };
                }
                let _ = store.upsert_symbol(&info);
            }
            let fetched = out.bars.len();
            for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
                let key = SeriesKey::new(&sym, iv, adj);
                store.upsert_bars(
                    &key,
                    &out.bars,
                    "tradingview",
                    Some(out.reached_start_of_history),
                )?;
            }
            let meta = store.series_meta(&split_key)?;
            results.push(BackfillIntervalResult {
                interval: iv.as_str().to_owned(),
                fetched_or_parsed_bars: fetched,
                stored_total_bars: meta.as_ref().map_or(fetched, |m| m.bar_count),
                earliest_ms: meta.as_ref().map(|m| m.earliest_ms),
                latest_ms: meta.as_ref().map(|m| m.latest_ms),
                source: "tradingview_historical".to_owned(),
            });
        }
    }

    Ok(DerivativesBackfillReport {
        db_path: db_path.display().to_string(),
        symbol: sym.ticker(),
        results,
    })
}

pub fn parse_ohlcv_csv(csv_path: &Path, interval: Interval) -> LabResult<Vec<OhlcvBar>> {
    let file = File::open(csv_path)?;
    let reader = BufReader::new(file);
    let mut raw_bars = Vec::new();

    for (line_idx, line_res) in reader.lines().enumerate() {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        if cols.len() < 5 {
            continue;
        }
        if line_idx == 0 && cols[0].chars().any(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let ts_ms = parse_flexible_timestamp_ms(cols[0])?;
        let open: f64 = cols[1].parse().map_err(|_| {
            LabError::InvalidSpec(format!(
                "CSV line {} invalid open `{}`",
                line_idx + 1,
                cols[1]
            ))
        })?;
        let high: f64 = cols[2].parse().map_err(|_| {
            LabError::InvalidSpec(format!(
                "CSV line {} invalid high `{}`",
                line_idx + 1,
                cols[2]
            ))
        })?;
        let low: f64 = cols[3].parse().map_err(|_| {
            LabError::InvalidSpec(format!(
                "CSV line {} invalid low `{}`",
                line_idx + 1,
                cols[3]
            ))
        })?;
        let close: f64 = cols[4].parse().map_err(|_| {
            LabError::InvalidSpec(format!(
                "CSV line {} invalid close `{}`",
                line_idx + 1,
                cols[4]
            ))
        })?;
        let volume: f64 = if cols.len() >= 6 && !cols[5].is_empty() {
            cols[5].parse().unwrap_or(0.0)
        } else {
            0.0
        };
        let norm_ts = canonicalize_bar_timestamp_ms(ts_ms, interval);
        raw_bars.push(OhlcvBar::new(norm_ts, open, high, low, close, volume));
    }
    Ok(normalize_bars(raw_bars))
}

fn parse_flexible_timestamp_ms(raw: &str) -> LabResult<i64> {
    let clean = raw.trim().trim_matches('"');
    if let Ok(num) = clean.parse::<i64>() {
        return Ok(if num.abs() < 100_000_000_000 {
            num * 1_000
        } else {
            num
        });
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(clean) {
        return Ok(dt.timestamp_millis());
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
    ] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(clean, fmt) {
            // Standard Vietnam CSV exports without timezone offset are ICT (UTC+7); convert to UTC epoch ms
            // except midnight 00:00:00 daily bars which remain UTC day anchor.
            let ts_sec = if ndt.time() == chrono::NaiveTime::MIN {
                ndt.and_utc().timestamp()
            } else {
                ndt.and_utc().timestamp() - 7 * 3_600
            };
            return Ok(ts_sec * 1_000);
        }
    }
    for fmt in ["%Y-%m-%d", "%Y%m%d", "%Y/%m/%d"] {
        if let Ok(nd) = NaiveDate::parse_from_str(clean, fmt)
            && let Some(ndt) = nd.and_hms_opt(0, 0, 0)
        {
            return Ok(Utc.from_utc_datetime(&ndt).timestamp_millis());
        }
    }
    Err(LabError::InvalidSpec(format!(
        "unrecognized CSV timestamp `{clean}`"
    )))
}
