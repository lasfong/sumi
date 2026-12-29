use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::model::truncate_utf8_bytes;
use crate::scanner::{
    ConfluenceWeightProfile, MarketRegime, PrecomputedCatalogMatrix, SIGNAL_CATALOG,
    SignalDirection, SignalOutputType, catalog_entry_index, find_catalog_entry,
    is_bidirectional_bool_signal,
};
use crate::trading::PositionSide;

/// Maximum parameter variants evaluated in a single deterministic sweep (`<= 64`).
pub const MAX_SWEEP_VARIANTS: usize = 64;

/// Maximum clause groups in a single [`DirectionalRuleLeg`] (`Milestone R16 / Wave 15`).
pub const MAX_RULE_GROUPS: usize = 4;

/// Maximum atomic signal clauses inside one [`SignalClauseGroup`] (`Milestone R16 / Wave 15`).
pub const MAX_CLAUSES_PER_GROUP: usize = 8;

/// Maximum UTF-8 byte length of [`CustomSignalRuleSpec::name`].
pub const MAX_RULE_NAME_BYTES: usize = 64;

/// Canonical rule-based strategy presets available in Sumi Strategy Lab (`Milestone R09 / R16 / QMV Workstation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StrategyPresetKind {
    #[default]
    SmaEmaTrendCross,
    RsiMeanReversion,
    MacdMomentum,
    BollingerSqueezeBreakout,
    DonchianAtrBreakout,
    RsiBollingerConfluence,
    CustomSignalRules,
    /// S1: QMV Mua Hỗ Trợ KT01 (Cạn cung / Spring + Cầu quay lại).
    QmvSupportVpa,
    /// S2: QMV Bắt Đáy An Toàn Đáy 2 Phân Kỳ Dương (`qmv-kt01-bot-010`).
    QmvSafeBottomDiv,
    /// S3: QMV Ichimoku V7 (`6-18-36`) Thuận Xu Hướng.
    QmvIchimokuV7,
    /// S4: QMV Vòng Quay Kép Dòng Tiền (`ProxyBB Z-50` `T+/T++/SW` Uốn 20–30).
    QmvDualCycleFlow,
    /// S5: QMV Tiết Cung & Vùng Tắc Nghẽn Bứt Phá (`Congestion Breakout`).
    QmvCongestionBreakout,
    /// S6: QMV Hội Tụ Đa Cổng 3 Trụ Cột (`Xu hướng + Dòng tiền Proxy + VPA/Ichimoku/Phân kỳ`).
    QmvMultiGateConfluence,
    /// S7: QMV Mua Chỉnh Sóng Tăng (`BB(15,2)` Tụt Dải Lần 2 / Phân Kỳ Ẩn + Khóa Bán Non `RSI > 70`).
    QmvTrendPullbackBb15,
    /// S8: QMV Vượt Cản & Retest Đỉnh Cũ Cạn Cung `2A-2` (`1/3 -> 2/3 -> 3/3`).
    QmvBreakoutRetest2A2,
    /// S9: Medio Keylevel — Kết Thúc Sóng Hồi (`CHoCH`) Tại Hợp Lưu Kim Cương (`Đỉnh Cũ == Fibo 0.5–0.618`).
    PaMedioPullbackChoch,
    /// S10: Chiến Lược "Tam Hợp" Chủ Lực (`QMV Blackbox >=3★ + Medio Keylevel + Nukida 123BO + Vol SMA5`).
    UnifiedTamHop123Bo,
    /// S11: Thuần Price Action Đa Khung Đánh 2 Chiều `T+0` (`Medio Keylevel + Nukida 123BO Long & Short`).
    PaTwoWayDerivatives,
    /// Sumi v4 Primary Equity Pillar (`7/7` Gates `2010–2026`): `PA Flip-Zone <= 2 touches × Causal Rolling VP60 × VPA 2A-2 / LVN` (`Native BB v4.1`).
    SumiV4PaFlipzoneVp,
}

impl StrategyPresetKind {
    pub const ALL: [Self; 19] = [
        Self::SumiV4PaFlipzoneVp,
        Self::SmaEmaTrendCross,
        Self::RsiMeanReversion,
        Self::MacdMomentum,
        Self::BollingerSqueezeBreakout,
        Self::DonchianAtrBreakout,
        Self::RsiBollingerConfluence,
        Self::CustomSignalRules,
        Self::QmvSupportVpa,
        Self::QmvSafeBottomDiv,
        Self::QmvIchimokuV7,
        Self::QmvDualCycleFlow,
        Self::QmvCongestionBreakout,
        Self::QmvMultiGateConfluence,
        Self::QmvTrendPullbackBb15,
        Self::QmvBreakoutRetest2A2,
        Self::PaMedioPullbackChoch,
        Self::UnifiedTamHop123Bo,
        Self::PaTwoWayDerivatives,
    ];

    /// The 12 canonical Unified QMV × Medio × Nukida & Sumi v4 playbooks (`SumiV4PaFlipzoneVp` + `S1..S11`).
    pub const QMV_PLAYBOOKS: [Self; 12] = [
        Self::SumiV4PaFlipzoneVp,
        Self::QmvSupportVpa,
        Self::QmvSafeBottomDiv,
        Self::QmvIchimokuV7,
        Self::QmvDualCycleFlow,
        Self::QmvCongestionBreakout,
        Self::QmvMultiGateConfluence,
        Self::QmvTrendPullbackBb15,
        Self::QmvBreakoutRetest2A2,
        Self::PaMedioPullbackChoch,
        Self::UnifiedTamHop123Bo,
        Self::PaTwoWayDerivatives,
    ];

    /// Returns `true` when this preset is retained strictly as an archival benchmark and
    /// retired from live capital deployment (`QmvSafeBottomDiv` / `qmv_s2`, 15y PIT CAGR `-2.28%`).
    #[inline]
    #[must_use]
    pub const fn is_deprecated_for_live_capital(self) -> bool {
        matches!(self, Self::QmvSafeBottomDiv)
    }

    /// Returns `true` when this preset evaluates [`PrecomputedCatalogMatrix`] signals.
    #[inline]
    #[must_use]
    pub const fn uses_catalog_matrix(self) -> bool {
        matches!(
            self,
            Self::CustomSignalRules
                | Self::QmvSupportVpa
                | Self::QmvSafeBottomDiv
                | Self::QmvDualCycleFlow
                | Self::QmvCongestionBreakout
                | Self::QmvMultiGateConfluence
                | Self::QmvTrendPullbackBb15
                | Self::QmvBreakoutRetest2A2
                | Self::PaMedioPullbackChoch
                | Self::UnifiedTamHop123Bo
                | Self::PaTwoWayDerivatives
        )
    }

    #[inline]
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::SmaEmaTrendCross => "SMA/EMA Cross",
            Self::RsiMeanReversion => "RSI Mean-Rev",
            Self::MacdMomentum => "MACD Momentum",
            Self::BollingerSqueezeBreakout => "BB Squeeze",
            Self::DonchianAtrBreakout => "Donchian ATR",
            Self::RsiBollingerConfluence => "RSI + BB Conf",
            Self::CustomSignalRules => "Custom Rules",
            Self::QmvSupportVpa => "S1 · Mua Hỗ Trợ KT01",
            Self::QmvSafeBottomDiv => "S2 · Đáy 2 Phân Kỳ",
            Self::QmvIchimokuV7 => "S3 · Ichimoku 6-18-36",
            Self::QmvDualCycleFlow => "S4 · Chu Kỳ Dòng Tiền",
            Self::QmvCongestionBreakout => "S5 · Tắc Nghẽn Bứt Phá",
            Self::QmvMultiGateConfluence => "S6 · Hội Tụ Đa Cổng",
            Self::QmvTrendPullbackBb15 => "S7 · Mua Chỉnh BB(15,2)",
            Self::QmvBreakoutRetest2A2 => "S8 · Vượt Cản Retest 2A-2",
            Self::PaMedioPullbackChoch => "S9 · Medio Keylevel CHoCH",
            Self::UnifiedTamHop123Bo => "S10 · Tam Hợp QMV×PA 123BO",
            Self::PaTwoWayDerivatives => "S11 · PA 2 Chiều VN30F/T+0",
            Self::SumiV4PaFlipzoneVp => "Sumi v4 · PA Flip-Zone×VP60×VPA",
        }
    }

    #[inline]
    #[must_use]
    pub const fn full_label(self) -> &'static str {
        match self {
            Self::SmaEmaTrendCross => "SMA/EMA Trend Crossover",
            Self::RsiMeanReversion => "RSI Mean Reversion",
            Self::MacdMomentum => "MACD Histogram Momentum",
            Self::BollingerSqueezeBreakout => "Bollinger Squeeze Breakout",
            Self::DonchianAtrBreakout => "Donchian Channel + ATR Breakout",
            Self::RsiBollingerConfluence => "RSI + Bollinger Band Confluence",
            Self::CustomSignalRules => "Composable Signal-Catalog Rule Builder",
            Self::QmvSupportVpa => "S1 · QMV Mua Hỗ Trợ KT01 (Cạn Cung / Spring)",
            Self::QmvSafeBottomDiv => "S2 · QMV Bắt Đáy An Toàn Đáy 2 Phân Kỳ Dương",
            Self::QmvIchimokuV7 => "S3 · QMV Ichimoku V7 (6-18-36) Thuận Xu Hướng",
            Self::QmvDualCycleFlow => "S4 · QMV Vòng Quay Kép Dòng Tiền (OHLCV Proxy)",
            Self::QmvCongestionBreakout => "S5 · QMV Tiết Cung & Tắc Nghẽn Bứt Phá",
            Self::QmvMultiGateConfluence => "S6 · QMV Hội Tụ Đa Cổng 3 Trụ Cột",
            Self::QmvTrendPullbackBb15 => {
                "S7 · QMV Mua Chỉnh Sóng Tăng BB(15,2) Lần 2 & Phân Kỳ Ẩn"
            }
            Self::QmvBreakoutRetest2A2 => "S8 · QMV Vượt Cản & Retest Đỉnh Cũ Cạn Cung 2A-2",
            Self::PaMedioPullbackChoch => {
                "S9 · Medio PA Kết Thúc Sóng Hồi (CHoCH) Hợp Lưu Kim Cương"
            }
            Self::UnifiedTamHop123Bo => {
                "S10 · Tam Hợp Chủ Lực (QMV Hộp Đen + Medio Keylevel + Nukida 123BO)"
            }
            Self::PaTwoWayDerivatives => {
                "S11 · Thuần PA Medio × Nukida 123BO Đánh 2 Chiều T+0 (VN30F/Crypto)"
            }
            Self::SumiV4PaFlipzoneVp => {
                "Sumi v4 Chủ Lực · PA Flip-Zone ≤2 Chạm × Rolling VP60 × VPA Tiết Cung (Native BB v4.1)"
            }
        }
    }

    #[inline]
    #[must_use]
    pub const fn summary_rule(self) -> &'static str {
        match self {
            Self::SmaEmaTrendCross => "Fast SMA crosses Slow EMA -> Fill at Next Open",
            Self::RsiMeanReversion => "RSI crosses out of Oversold/Overbought -> Exit at Midline",
            Self::MacdMomentum => "MACD Hist zero-cross aligned with Trend EMA -> Next Open",
            Self::BollingerSqueezeBreakout => {
                "Prior bandwidth <= Max Squeeze% + Close breaks outer Band"
            }
            Self::DonchianAtrBreakout => {
                "Close breaks prior N-bar High/Low channel -> M-bar channel exit"
            }
            Self::RsiBollingerConfluence => {
                "Close pierces Bollinger Band + RSI extreme -> Mid-Band exit"
            }
            Self::CustomSignalRules => {
                "2-Level AND/OR Signal-Catalog Clauses + Confluence Gate -> Open[T+1]"
            }
            Self::QmvSupportVpa => {
                "Gần Hỗ trợ + Cạn cung >=2p / Spring + Cầu quay lại -> Trailing 2/3 sóng"
            }
            Self::QmvSafeBottomDiv => {
                "Đáy 2 Phân kỳ Dương xác nhận (RSI/MACD/CCI) + Nến đảo chiều -> SL đáy Pivot"
            }
            Self::QmvIchimokuV7 => {
                "Trên MA50 & Mây Kumo QMV (6-18-36) + TK thuận + Chikou thoáng -> Thoát Kijun(18)"
            }
            Self::QmvDualCycleFlow => {
                "ProxyBB Z-50 (T+/T++/SW) uốn lên từ vùng 20-30 -> Chốt vùng bão hòa 75-80"
            }
            Self::QmvCongestionBreakout => {
                "Vùng tắc nghẽn / Tiết cung bứt phá hộp tích lũy kèm RVOL -> SL giữa hộp"
            }
            Self::QmvMultiGateConfluence => {
                "Hội tụ Chế độ TT VNINDEX + Dòng tiền Proxy + Tín hiệu VPA/Ichimoku/Phân kỳ"
            }
            Self::QmvTrendPullbackBb15 => {
                "Uptrend trên MA50 + BB(15,2) tụt dải dưới lần 2 / Phân kỳ ẩn -> Khóa bán non RSI>70"
            }
            Self::QmvBreakoutRetest2A2 => {
                "Vượt kháng cự 2/3 thân nến -> Retest đỉnh cũ cạn cung 2A-2 -> Scale-in 3 lô"
            }
            Self::PaMedioPullbackChoch => {
                "Uptrend Medio + Sóng hồi về Đỉnh cũ == Fibo 0.5–0.618 + CHoCH -> Dời SL theo Keylevel"
            }
            Self::UnifiedTamHop123Bo => {
                "QMV >=3★ Tốt hơn + Thuận Keylevel Medio + Kích hoạt 123BO Nukida + Vol > SMA5"
            }
            Self::PaTwoWayDerivatives => {
                "Medio Keylevel + Nukida 123BO Long & Short 2 chiều T+0 -> Dời Hòa vốn ở +1R"
            }
            Self::SumiV4PaFlipzoneVp => {
                "Native BB v4.1 Tiền vào + Flip-Zone ≤2 chạm × Rolling VP60 × VPA 2A-2/LVN -> R:R>=1.2 & Nuôi sóng 2/3"
            }
        }
    }
}

/// Permitted position directionality for strategy execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StrategyDirectionMode {
    #[default]
    LongOnly,
    ShortOnly,
    LongShort,
}

impl StrategyDirectionMode {
    pub const ALL: [Self; 3] = [Self::LongOnly, Self::ShortOnly, Self::LongShort];

    #[inline]
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::LongOnly => "Long",
            Self::ShortOnly => "Short",
            Self::LongShort => "L+S",
        }
    }

    #[inline]
    #[must_use]
    pub const fn allows_side(self, side: PositionSide) -> bool {
        match (self, side) {
            (Self::LongOnly, PositionSide::Long)
            | (Self::ShortOnly, PositionSide::Short)
            | (Self::LongShort, _) => true,
            (Self::LongOnly, PositionSide::Short) | (Self::ShortOnly, PositionSide::Long) => false,
        }
    }
}

/// Causal position-sizing rule evaluated at `Open[i]` when an entry or reversal fills.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PositionSizingMode {
    /// Allocate `pct` (`1.0..=100.0%`) of current mark-to-market equity.
    PercentEquity(f64),
    /// Risk `risk_pct` (`0.1..=20.0%`) of equity divided by unit initial stop distance.
    RiskPercentPerTrade(f64),
    /// Allocate a fixed quote-currency notional capped by `equity * max_leverage`.
    FixedNotional(f64),
}

impl Default for PositionSizingMode {
    fn default() -> Self {
        Self::PercentEquity(95.0)
    }
}

impl PositionSizingMode {
    pub fn sanitize(&mut self) {
        match self {
            Self::PercentEquity(pct) => {
                if !pct.is_finite() {
                    *pct = 95.0;
                }
                *pct = pct.clamp(1.0, 100.0);
            }
            Self::RiskPercentPerTrade(pct) => {
                if !pct.is_finite() {
                    *pct = 1.5;
                }
                *pct = pct.clamp(0.1, 20.0);
            }
            Self::FixedNotional(notional) => {
                if !notional.is_finite() {
                    *notional = 25_000.0;
                }
                *notional = notional.clamp(10.0, 1.0e12);
            }
        }
    }

    #[must_use]
    pub fn short_label(self) -> String {
        match self {
            Self::PercentEquity(pct) => format!("{pct:.0}% Eq"),
            Self::RiskPercentPerTrade(pct) => format!("{pct:.1}% Risk"),
            Self::FixedNotional(n) => format!("Fix {n:.0}"),
        }
    }
}

/// Tunable indicator & threshold parameters shared across [`StrategyPresetKind`] variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StrategyParams {
    // Trend Crossover (`SmaEmaTrendCross`)
    pub fast_sma: usize,
    pub slow_ema: usize,

    // RSI (`RsiMeanReversion`, `RsiBollingerConfluence`)
    pub rsi_period: usize,
    pub rsi_oversold: f64,
    pub rsi_overbought: f64,
    pub rsi_exit_midline: f64,
    pub rsi_confluence_buy: f64,
    pub rsi_confluence_sell: f64,

    // MACD (`MacdMomentum`)
    pub macd_fast: usize,
    pub macd_slow: usize,
    pub macd_signal: usize,
    /// Optional trend filter EMA period (`0` = disabled).
    pub macd_trend_ema: usize,

    // Bollinger Bands (`BollingerSqueezeBreakout`, `RsiBollingerConfluence`)
    pub bb_period: usize,
    pub bb_std_mult: f64,
    pub max_squeeze_bw_pct: f64,

    // Donchian + ATR (`DonchianAtrBreakout` & ATR-based stops)
    pub donchian_entry_period: usize,
    pub donchian_exit_period: usize,
    pub atr_period: usize,

    // QMV Strategy Family Parameters (`S1..S6` — low-dimensional to prevent overfitting)
    /// S1 support window (`20` or `40` bars).
    pub qmv_support_window: usize,
    /// Minimum relative volume confirmation (`1.0..=2.5`).
    pub qmv_rvol_confirm: f64,
    /// Trailing mode (`0 = QMV 2/3 Wave`, `1 = MA20/Kijun Close Break`).
    pub qmv_trail_mode: u8,
    /// S2 oscillator (`0 = Any RSI/MACD/CCI`, `1 = RSI14`, `2 = MACD`, `3 = CCI14`).
    pub qmv_div_osc: u8,
    /// S2 candle confirmation (`0 = Close > PrevClose`, `1 = Bullish Pattern / Spring`).
    pub qmv_confirm_mode: u8,
    /// S3 Ichimoku variant (`0 = QMV V7 6-18-36`, `1 = QMV Short 3-6-18`, `2 = Classic 9-26-52`, `3 = Modern 5-Day 10-30-60`).
    pub qmv_ichi_variant: u8,
    /// Optional explicit Ichimoku Tenkan-sen override (`Some(6 | 9 | 10)`).
    #[serde(default)]
    pub ichi_tenkan: Option<usize>,
    /// Optional explicit Ichimoku Kijun-sen & displacement override (`Some(18 | 26 | 30)`).
    #[serde(default)]
    pub ichi_kijun: Option<usize>,
    /// Optional explicit Ichimoku Senkou Span B override (`Some(36 | 52 | 60)`).
    #[serde(default)]
    pub ichi_senkou_b: Option<usize>,
    /// Optional Bollinger lookback override for `S7` (`None` = canonical `15`; `Some(20)` = classic `BB(20,2)` comparison).
    #[serde(default)]
    pub qmv_bb_period: Option<usize>,
    /// S4 ProxyBB Z-50 horizon pair (`0 = T+ 03+05`, `1 = T++ 05+10`, `2 = Swing 10+20`).
    pub qmv_flow_horizon_pair: u8,
    /// S4 low turn-up zone (`20..=35`).
    pub qmv_flow_low_zone: f64,
    /// S4 high saturation turn-down zone (`65..=85`).
    pub qmv_flow_high_zone: f64,
    /// S6 / S1 / S5 market regime gate against `VNINDEX` (`true` = block entries when VNINDEX is Downtrend).
    pub qmv_use_vnindex_gate: bool,
    /// S6 minimum confluence pillars (`2` or `3` out of 3).
    pub qmv_min_pillars: u8,

    // Mũi A — Opt-in Experimental Dials (default `false` to preserve 100% golden_01..11 invariants)
    /// Enforces *"Quá Tam Ba Bận"* (`support_touches <= 2` & `keylevel_touches <= 2`, penalizing `>= 3` touches) on `S1, S8, S9, S10`.
    #[serde(default)]
    pub enforce_max_2_zone_touches: bool,
    /// Skips same-direction chase entries after 3 consecutive up/down closes expanding `>= 2.2 * ATR(14)` near resistance/support.
    #[serde(default)]
    pub skip_after_3bar_directional_run: bool,
    /// On `S11` (`VN30F1M` / `T+0`), permits reversal entries on causal Liquidity Sweep + `123BO` with `Room >= 1.5R` without waiting for lagging HTF Medio flip.
    #[serde(default)]
    pub s11_relax_htf_bias_on_sweep: bool,
    /// Internal rule-stacking stage selector for Sequential Ablation (`0` = full standard evaluation, `1` = naked core trigger, `2` = +structure/zone filter).
    #[serde(default)]
    pub ablation_stack_stage: u8,
    /// `Sumi v4` (`SumiV4PaFlipzoneVp`) prior-bar relative volume dry-up ceiling (`cand_v411_1_pa_flipzone_vp` sealed `0.75`).
    #[serde(default = "default_v4_dry_rvol_max")]
    pub v4_dry_rvol_max: f64,
    /// `Sumi v4` (`SumiV4PaFlipzoneVp`) LVN / Open-Air `2/3` breakout relative volume floor (`cand_v411_1_pa_flipzone_vp` sealed `1.25`).
    #[serde(default = "default_v4_bo_rvol_min")]
    pub v4_bo_rvol_min: f64,
    /// `Sumi v4` (`SumiV4PaFlipzoneVp`) `R2` Causal Rolling VP60 HVN `R:R >= 1.2` & 3-day `>= 2.0 * ATR14` exhaustion veto (`true`).
    #[serde(default = "default_v4_use_rr_veto")]
    pub v4_use_vp_rr_and_exhaustion_veto: bool,
}

const fn default_v4_dry_rvol_max() -> f64 {
    0.75
}

const fn default_v4_bo_rvol_min() -> f64 {
    1.25
}

const fn default_v4_use_rr_veto() -> bool {
    true
}

impl Default for StrategyParams {
    fn default() -> Self {
        Self {
            fast_sma: 20,
            slow_ema: 50,
            rsi_period: 14,
            rsi_oversold: 30.0,
            rsi_overbought: 70.0,
            rsi_exit_midline: 50.0,
            rsi_confluence_buy: 38.0,
            rsi_confluence_sell: 62.0,
            macd_fast: 12,
            macd_slow: 26,
            macd_signal: 9,
            macd_trend_ema: 50,
            bb_period: 20,
            bb_std_mult: 2.0,
            max_squeeze_bw_pct: 12.0,
            donchian_entry_period: 20,
            donchian_exit_period: 10,
            atr_period: 14,
            qmv_support_window: 20,
            qmv_rvol_confirm: 1.15,
            qmv_trail_mode: 0,
            qmv_div_osc: 0,
            qmv_confirm_mode: 0,
            qmv_ichi_variant: 0,
            ichi_tenkan: None,
            ichi_kijun: None,
            ichi_senkou_b: None,
            qmv_bb_period: None,
            qmv_flow_horizon_pair: 1,
            qmv_flow_low_zone: 30.0,
            qmv_flow_high_zone: 75.0,
            qmv_use_vnindex_gate: true,
            qmv_min_pillars: 2,
            enforce_max_2_zone_touches: false,
            skip_after_3bar_directional_run: false,
            s11_relax_htf_bias_on_sweep: false,
            ablation_stack_stage: 0,
            v4_dry_rvol_max: 0.75,
            v4_bo_rvol_min: 1.25,
            v4_use_vp_rr_and_exhaustion_veto: true,
        }
    }
}

impl StrategyParams {
    /// Clamps every parameter to a finite, domain-valid range (`serde` untrusted input safe).
    pub fn sanitize(&mut self) {
        self.fast_sma = self.fast_sma.clamp(2, 200);
        self.slow_ema = self.slow_ema.clamp(3, 250);
        if self.slow_ema <= self.fast_sma {
            self.slow_ema = (self.fast_sma + 1).min(250);
            if self.fast_sma >= self.slow_ema {
                self.fast_sma = self.slow_ema.saturating_sub(1).max(2);
            }
        }

        self.rsi_period = self.rsi_period.clamp(2, 200);
        if !self.rsi_oversold.is_finite() {
            self.rsi_oversold = 30.0;
        }
        self.rsi_oversold = self.rsi_oversold.clamp(5.0, 48.0);
        if !self.rsi_overbought.is_finite() {
            self.rsi_overbought = 70.0;
        }
        self.rsi_overbought = self.rsi_overbought.clamp(52.0, 95.0);
        if !self.rsi_exit_midline.is_finite() {
            self.rsi_exit_midline = 50.0;
        }
        self.rsi_exit_midline = self
            .rsi_exit_midline
            .clamp(self.rsi_oversold + 1.0, self.rsi_overbought - 1.0);

        if !self.rsi_confluence_buy.is_finite() {
            self.rsi_confluence_buy = 38.0;
        }
        self.rsi_confluence_buy = self.rsi_confluence_buy.clamp(5.0, 49.0);
        if !self.rsi_confluence_sell.is_finite() {
            self.rsi_confluence_sell = 62.0;
        }
        self.rsi_confluence_sell = self.rsi_confluence_sell.clamp(51.0, 95.0);

        self.macd_fast = self.macd_fast.clamp(2, 120);
        self.macd_slow = self.macd_slow.clamp(3, 250);
        if self.macd_slow <= self.macd_fast {
            self.macd_slow = (self.macd_fast + 1).min(250);
            if self.macd_fast >= self.macd_slow {
                self.macd_fast = self.macd_slow.saturating_sub(1).max(2);
            }
        }
        self.macd_signal = self.macd_signal.clamp(2, 120);
        if self.macd_trend_ema == 1 {
            self.macd_trend_ema = 2;
        } else if self.macd_trend_ema > 250 {
            self.macd_trend_ema = 250;
        }

        self.bb_period = self.bb_period.clamp(2, 200);
        if !self.bb_std_mult.is_finite() {
            self.bb_std_mult = 2.0;
        }
        self.bb_std_mult = self.bb_std_mult.clamp(0.5, 5.0);
        if !self.max_squeeze_bw_pct.is_finite() {
            self.max_squeeze_bw_pct = 12.0;
        }
        self.max_squeeze_bw_pct = self.max_squeeze_bw_pct.clamp(0.5, 100.0);

        self.donchian_entry_period = self.donchian_entry_period.clamp(2, 250);
        self.donchian_exit_period = self.donchian_exit_period.clamp(2, 250);
        self.atr_period = self.atr_period.clamp(2, 200);

        self.qmv_support_window = self.qmv_support_window.clamp(5, 120);
        if !self.qmv_rvol_confirm.is_finite() {
            self.qmv_rvol_confirm = 1.15;
        }
        self.qmv_rvol_confirm = self.qmv_rvol_confirm.clamp(0.5, 5.0);
        self.qmv_trail_mode = self.qmv_trail_mode.min(2);
        self.qmv_div_osc = self.qmv_div_osc.min(3);
        self.qmv_confirm_mode = self.qmv_confirm_mode.min(1);
        self.qmv_ichi_variant = self.qmv_ichi_variant.min(3);
        self.ichi_tenkan = self.ichi_tenkan.map(|v| v.clamp(2, 250));
        self.ichi_kijun = self.ichi_kijun.map(|v| v.clamp(3, 250));
        self.ichi_senkou_b = self.ichi_senkou_b.map(|v| v.clamp(4, 500));
        self.qmv_bb_period = self.qmv_bb_period.map(|v| v.clamp(5, 200));
        self.qmv_flow_horizon_pair = self.qmv_flow_horizon_pair.min(2);
        if !self.qmv_flow_low_zone.is_finite() {
            self.qmv_flow_low_zone = 30.0;
        }
        self.qmv_flow_low_zone = self.qmv_flow_low_zone.clamp(10.0, 48.0);
        if !self.qmv_flow_high_zone.is_finite() {
            self.qmv_flow_high_zone = 75.0;
        }
        self.qmv_flow_high_zone = self.qmv_flow_high_zone.clamp(52.0, 95.0);
        self.qmv_min_pillars = self.qmv_min_pillars.clamp(2, 4);
        self.ablation_stack_stage = self.ablation_stack_stage.min(2);
        if !self.v4_dry_rvol_max.is_finite() {
            self.v4_dry_rvol_max = 0.75;
        }
        self.v4_dry_rvol_max = self.v4_dry_rvol_max.clamp(0.50, 1.00);
        if !self.v4_bo_rvol_min.is_finite() {
            self.v4_bo_rvol_min = 1.25;
        }
        self.v4_bo_rvol_min = self.v4_bo_rvol_min.clamp(1.05, 1.80);
    }

    #[must_use]
    pub fn summary_for_preset(&self, preset: StrategyPresetKind) -> String {
        match preset {
            StrategyPresetKind::SmaEmaTrendCross => {
                format!("SMA({}) / EMA({})", self.fast_sma, self.slow_ema)
            }
            StrategyPresetKind::RsiMeanReversion => format!(
                "RSI({}) {:.0}/{:.0}->Exit {:.0}",
                self.rsi_period, self.rsi_oversold, self.rsi_overbought, self.rsi_exit_midline
            ),
            StrategyPresetKind::MacdMomentum => {
                if self.macd_trend_ema >= 2 {
                    format!(
                        "MACD({},{},{})+EMA({})",
                        self.macd_fast, self.macd_slow, self.macd_signal, self.macd_trend_ema
                    )
                } else {
                    format!(
                        "MACD({},{},{})",
                        self.macd_fast, self.macd_slow, self.macd_signal
                    )
                }
            }
            StrategyPresetKind::BollingerSqueezeBreakout => format!(
                "BB({},{:.1}) Sqz<={:.0}%",
                self.bb_period, self.bb_std_mult, self.max_squeeze_bw_pct
            ),
            StrategyPresetKind::DonchianAtrBreakout => format!(
                "Donchian({}/{}) ATR({})",
                self.donchian_entry_period, self.donchian_exit_period, self.atr_period
            ),
            StrategyPresetKind::RsiBollingerConfluence => format!(
                "RSI({})<{:.0}/>{:.0} + BB({},{:.1})",
                self.rsi_period,
                self.rsi_confluence_buy,
                self.rsi_confluence_sell,
                self.bb_period,
                self.bb_std_mult
            ),
            StrategyPresetKind::CustomSignalRules => "Custom Signal Rules".to_owned(),
            StrategyPresetKind::QmvSupportVpa => format!(
                "HT({})·RVOL>={:.2}·{}",
                self.qmv_support_window,
                self.qmv_rvol_confirm,
                if self.qmv_trail_mode == 0 {
                    "Trail 2/3"
                } else {
                    "MA20"
                }
            ),
            StrategyPresetKind::QmvSafeBottomDiv => {
                let osc = match self.qmv_div_osc {
                    1 => "RSI14",
                    2 => "MACD",
                    3 => "CCI14",
                    _ => "AnyDiv",
                };
                let cfm = if self.qmv_confirm_mode == 0 {
                    "CloseUp"
                } else {
                    "Pattern"
                };
                format!("{osc}+{cfm}")
            }
            StrategyPresetKind::QmvIchimokuV7 => {
                if self.ichi_tenkan.is_some()
                    || self.ichi_kijun.is_some()
                    || self.ichi_senkou_b.is_some()
                {
                    let tk = self.ichi_tenkan.unwrap_or(6);
                    let kj = self.ichi_kijun.unwrap_or(tk * 3);
                    let sb = self.ichi_senkou_b.unwrap_or(kj * 2);
                    format!("Ichi({tk}-{kj}-{sb})·RVOL>={:.1}", self.qmv_rvol_confirm)
                } else {
                    let v = match self.qmv_ichi_variant {
                        1 => "Ichi(3-6-18)",
                        2 => "Ichi(9-26-52)",
                        3 => "Ichi(10-30-60)",
                        _ => "IchiQMV(6-18-36)",
                    };
                    format!("{v}·RVOL>={:.1}", self.qmv_rvol_confirm)
                }
            }
            StrategyPresetKind::QmvDualCycleFlow => {
                let hp = match self.qmv_flow_horizon_pair {
                    0 => "T+2(05/20)",
                    1 => "T+(03/10)",
                    _ => "SW(10/50)",
                };
                format!(
                    "{hp} {:.0}->{:.0}",
                    self.qmv_flow_low_zone, self.qmv_flow_high_zone
                )
            }
            StrategyPresetKind::QmvCongestionBreakout => format!(
                "Sqz<={:.0}%·RVOL>={:.1}",
                self.max_squeeze_bw_pct, self.qmv_rvol_confirm
            ),
            StrategyPresetKind::QmvMultiGateConfluence => format!(
                "{}/4 Trụ·VNIDX={}·{}",
                self.qmv_min_pillars,
                if self.qmv_use_vnindex_gate {
                    "ON"
                } else {
                    "OFF"
                },
                if self.qmv_trail_mode == 0 {
                    "SL HỗTrợ+2/3"
                } else {
                    "FixedSL"
                }
            ),
            StrategyPresetKind::SumiV4PaFlipzoneVp => format!(
                "FlipVP60·Dry<={:.2}·BO>={:.2}·RR={}",
                self.v4_dry_rvol_max,
                self.v4_bo_rvol_min,
                if self.v4_use_vp_rr_and_exhaustion_veto {
                    "ON"
                } else {
                    "OFF"
                }
            ),
            StrategyPresetKind::QmvTrendPullbackBb15 => {
                let bp = self.qmv_bb_period.unwrap_or(15);
                format!(
                    "BB({bp},{:.1})·Dip2·RVOL>={:.1}",
                    self.bb_std_mult, self.qmv_rvol_confirm
                )
            }
            StrategyPresetKind::QmvBreakoutRetest2A2 => {
                format!("Retest2A2·RVOL>={:.1}", self.qmv_rvol_confirm)
            }
            StrategyPresetKind::PaMedioPullbackChoch => "Medio·Keylevel+CHoCH".to_owned(),
            StrategyPresetKind::UnifiedTamHop123Bo => {
                format!("TamHop(QMV+Medio+123BO)·RVOL>={:.1}", self.qmv_rvol_confirm)
            }
            StrategyPresetKind::PaTwoWayDerivatives => "PA·Medio×123BO·2Way·+1R-BE".to_owned(),
        }
    }
}

/// Protective stop-loss, take-profit, trailing-stop, pyramiding, scale-out, and holding-period rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StopTakeConfig {
    pub stop_loss_pct: Option<f64>,
    pub stop_loss_atr_mult: Option<f64>,
    pub take_profit_pct: Option<f64>,
    pub take_profit_rr_mult: Option<f64>,
    pub trailing_stop_atr_mult: Option<f64>,
    pub max_holding_bars: Option<usize>,
    /// Minimum bars held before exits can trigger (`0` general, `2` for Vietnam `T+2` spot).
    pub min_holding_bars: usize,
    /// Optional QMV Support-Zone Stop Loss lookback (`min(Low[t-N..t]) - 0.35 * ATR`).
    pub support_stop_lookback: Option<usize>,
    /// Enables QMV `2/3`-Wave Trailing Stop (`anchor + 2/3 * (peak - anchor)` once wave >= `1.8 * ATR`).
    pub qmv_wave_trailing_2_3: bool,
    /// Maximum concurrent same-direction scale-in tranches (`1` = single entry, up to `5` pyramiding tranches).
    pub max_pyramiding: usize,
    /// Optional partial take-profit fraction (`10.0..=90.0%` of unlocked position closed at `tp1_pct`).
    pub scale_out_pct: Option<f64>,
    /// Optional first partial take-profit target in `%` from average entry (`0.5..=200.0%`).
    pub tp1_pct: Option<f64>,
    /// Optional post-close Simple Moving Average trailing stop period (e.g. `20` for MA20 trailing).
    pub trailing_ma_period: Option<usize>,
    /// Optional post-close Ichimoku Kijun-sen midpoint trailing stop period (e.g. `18` or `26`).
    pub trailing_kijun_period: Option<usize>,
    /// When `true` and intrabar sub-bars are supplied, resolves dual-touch SL/TP bars chronologically.
    pub use_bar_magnifier: bool,
    /// Milestone M4: Pre-trade causal `Reward / Risk` gate (`Some(1.0)` rejects entries with `RR <= 1.0`).
    #[serde(default)]
    pub min_pretrade_rr: Option<f64>,
    /// Milestone M4: QMV `T+3/T+4` Setup Time-Stop (`Some(4)` exits stalled breakouts that fail to gain after `N` bars).
    #[serde(default)]
    pub setup_time_stop_bars: Option<usize>,
    /// Milestone M4: `Cut 1/2` rescue selling ONLY settled tranches when support breaks during multi-tranche scaling.
    #[serde(default)]
    pub cut_half_rescue_on_support_break: bool,
    /// Milestone M4: Hybrid structural trailing stop ratcheting to Medio's `imp_keylevel` (combined with `2/3` wave).
    #[serde(default)]
    pub medio_keylevel_trailing: bool,
    /// Milestone M4: Auto-shifts protective Stop-Loss to `entry_price` once unrealized profit reaches `+1.0R`.
    #[serde(default)]
    pub auto_breakeven_at_1r: bool,
    /// `v3.2.1` Hybrid Offense (`Core-Trend 50% + Swing-Trim 50%`): when `true` and `qmv_wave_trailing_2_3`
    /// triggers, trims `50%` at the `2/3`-wave profit stop while letting the `50%` Core-Trend tranche ride
    /// `SMA(50)` / `Kijun(18)` with a breakeven floor so secular multi-bagger waves are never choked early.
    #[serde(default)]
    pub hybrid_core_trend_half: bool,
    /// `v3.2.1` Anti-ATO FOMO Slippage Gate: maximum allowed morning opening gap (`%` above `Close[signal_bar]`,
    /// e.g. `Some(1.5)`) before switching to a causal `Limit Touch-Line` order (`limit_retest_touch_bars`).
    #[serde(default)]
    pub max_entry_gap_up_pct: Option<f64>,
    /// Number of subsequent bars (`1..=5`) a causal `Limit Touch-Line` buy order stays active when `Open[T+1]` gaps `> max_entry_gap_up_pct`.
    #[serde(default)]
    pub limit_retest_touch_bars: u8,
    /// When `true`, suppresses strategy-specific `long_exit / short_exit / reversal` triggers so a standardized
    /// exit harness (`SL -8% + Trailing SMA50 + Time-stop T+5`) can isolate pure entry-signal alpha.
    #[serde(default)]
    pub suppress_signal_exits: bool,
}

impl Default for StopTakeConfig {
    fn default() -> Self {
        Self {
            stop_loss_pct: Some(5.0),
            stop_loss_atr_mult: None,
            take_profit_pct: Some(12.0),
            take_profit_rr_mult: None,
            trailing_stop_atr_mult: None,
            max_holding_bars: None,
            min_holding_bars: 0,
            support_stop_lookback: None,
            qmv_wave_trailing_2_3: false,
            max_pyramiding: 1,
            scale_out_pct: None,
            tp1_pct: None,
            trailing_ma_period: None,
            trailing_kijun_period: None,
            use_bar_magnifier: false,
            min_pretrade_rr: None,
            setup_time_stop_bars: None,
            cut_half_rescue_on_support_break: false,
            medio_keylevel_trailing: false,
            auto_breakeven_at_1r: false,
            hybrid_core_trend_half: false,
            max_entry_gap_up_pct: None,
            limit_retest_touch_bars: 0,
            suppress_signal_exits: false,
        }
    }
}

impl StopTakeConfig {
    pub fn sanitize(&mut self) {
        self.stop_loss_pct = sanitize_opt_range(self.stop_loss_pct, 0.1, 80.0);
        self.stop_loss_atr_mult = sanitize_opt_range(self.stop_loss_atr_mult, 0.2, 20.0);
        self.take_profit_pct = sanitize_opt_range(self.take_profit_pct, 0.1, 500.0);
        self.take_profit_rr_mult = sanitize_opt_range(self.take_profit_rr_mult, 0.2, 20.0);
        self.trailing_stop_atr_mult = sanitize_opt_range(self.trailing_stop_atr_mult, 0.2, 20.0);
        self.min_holding_bars = self.min_holding_bars.min(30);
        self.support_stop_lookback = self.support_stop_lookback.map(|w| w.clamp(3, 120));
        self.max_pyramiding = self.max_pyramiding.clamp(1, 5);
        self.scale_out_pct = sanitize_opt_range(self.scale_out_pct, 10.0, 90.0);
        self.tp1_pct = sanitize_opt_range(self.tp1_pct, 0.5, 200.0);
        self.trailing_ma_period = self.trailing_ma_period.map(|p| p.clamp(5, 200));
        self.trailing_kijun_period = self.trailing_kijun_period.map(|p| p.clamp(5, 120));
        self.min_pretrade_rr = sanitize_opt_range(self.min_pretrade_rr, 0.2, 10.0);
        self.setup_time_stop_bars = self.setup_time_stop_bars.map(|b| b.clamp(2, 30));
        self.max_entry_gap_up_pct = sanitize_opt_range(self.max_entry_gap_up_pct, 0.2, 15.0);
        self.limit_retest_touch_bars = self.limit_retest_touch_bars.min(8);
        if let Some(max_h) = self.max_holding_bars {
            let clean = max_h.clamp(1, 10_000).max(self.min_holding_bars.max(1));
            self.max_holding_bars = Some(clean);
        }
    }
}

#[inline]
fn sanitize_opt_range(val: Option<f64>, min: f64, max: f64) -> Option<f64> {
    val.filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v.clamp(min, max))
}

/// Boolean combinator joining clauses within a group or groups within a [`DirectionalRuleLeg`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LogicalCombinator {
    #[default]
    AllAnd,
    AnyOr,
}

impl LogicalCombinator {
    pub const ALL: [Self; 2] = [Self::AllAnd, Self::AnyOr];

    #[inline]
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::AllAnd => "AND",
            Self::AnyOr => "OR",
        }
    }
}

/// Scalar comparison & crossover operator for [`SignalOutputType::Float`] catalog signals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum FloatCmpOp {
    #[default]
    Gt,
    Gte,
    Lt,
    Lte,
    CrossAbove,
    CrossBelow,
}

impl FloatCmpOp {
    pub const ALL: [Self; 6] = [
        Self::Gt,
        Self::Gte,
        Self::Lt,
        Self::Lte,
        Self::CrossAbove,
        Self::CrossBelow,
    ];

    #[inline]
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Gt => ">",
            Self::Gte => ">=",
            Self::Lt => "<",
            Self::Lte => "<=",
            Self::CrossAbove => "Cross ▲",
            Self::CrossBelow => "Cross ▼",
        }
    }
}

/// 6-bit mask over [`MarketRegime::ALL_FILTERABLE`] (`Uptrend=1<<0` .. `Neutral=1<<5`).
pub type RegimeBitmask = u8;

/// Type-checked predicate matched against a [`SIGNAL_CATALOG`] entry (`Milestone R16 / Wave 15`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SignalPredicate {
    BoolIs(bool),
    FloatCmp { op: FloatCmpOp, threshold: f64 },
    RegimeIn { mask: RegimeBitmask },
}

impl Default for SignalPredicate {
    fn default() -> Self {
        Self::BoolIs(true)
    }
}

/// Single quality-gated `SIGNAL_CATALOG` clause inside a [`SignalClauseGroup`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SignalClause {
    pub catalog_id: String,
    pub predicate: SignalPredicate,
    /// Optional `Bullish`/`Bearish` filter for bidirectional `Bool` signals (`sr.prior_20b_breakout`,
    /// `structure.swing_bos`, `divergence.rsi_hidden_or_classic`) when `BoolIs(true)`.
    pub direction_filter: Option<SignalDirection>,
}

impl Default for SignalClause {
    fn default() -> Self {
        Self {
            catalog_id: "technical.macd_bull_cross".to_owned(),
            predicate: SignalPredicate::BoolIs(true),
            direction_filter: None,
        }
    }
}

impl SignalClause {
    /// Creates a well-typed default clause for `catalog_id` biased toward `preferred_dir`.
    #[must_use]
    pub fn default_for_catalog(catalog_id: &str, preferred_dir: Option<SignalDirection>) -> Self {
        let is_bear = preferred_dir == Some(SignalDirection::Bearish);
        let (predicate, direction_filter) = match find_catalog_entry(catalog_id) {
            Some(entry) => match entry.output_type {
                SignalOutputType::Bool => {
                    let df = if is_bidirectional_bool_signal(entry.id) {
                        preferred_dir
                    } else {
                        None
                    };
                    (SignalPredicate::BoolIs(true), df)
                }
                SignalOutputType::Float => {
                    let (op, threshold) = if entry.id == "volume.relative_volume" {
                        (FloatCmpOp::Gte, 2.0)
                    } else if is_bear {
                        (FloatCmpOp::Lte, -15.0)
                    } else {
                        (FloatCmpOp::Gte, 15.0)
                    };
                    (SignalPredicate::FloatCmp { op, threshold }, None)
                }
                SignalOutputType::Enum => {
                    let mask = if is_bear {
                        MarketRegime::Downtrend.bit()
                    } else {
                        MarketRegime::Uptrend.bit() | MarketRegime::Recovery.bit()
                    };
                    (SignalPredicate::RegimeIn { mask }, None)
                }
            },
            None => (SignalPredicate::BoolIs(true), None),
        };
        Self {
            catalog_id: catalog_id.to_owned(),
            predicate,
            direction_filter,
        }
    }

    pub fn sanitize(&mut self) {
        self.catalog_id = self.catalog_id.trim().to_owned();
        truncate_utf8_bytes(&mut self.catalog_id, MAX_RULE_NAME_BYTES);
        if let Some(entry) = find_catalog_entry(&self.catalog_id) {
            match entry.output_type {
                SignalOutputType::Bool => {
                    let expected = match self.predicate {
                        SignalPredicate::BoolIs(b) => b,
                        SignalPredicate::FloatCmp { .. } | SignalPredicate::RegimeIn { .. } => true,
                    };
                    self.predicate = SignalPredicate::BoolIs(expected);
                    if !expected || !is_bidirectional_bool_signal(entry.id) {
                        self.direction_filter = None;
                    }
                }
                SignalOutputType::Float => {
                    let (op, raw_thr) = match self.predicate {
                        SignalPredicate::FloatCmp { op, threshold } => (op, threshold),
                        SignalPredicate::BoolIs(b) => {
                            (FloatCmpOp::Gte, if b { 15.0 } else { -15.0 })
                        }
                        SignalPredicate::RegimeIn { .. } => (FloatCmpOp::Gte, 0.0),
                    };
                    let clean_thr = if raw_thr.is_finite() {
                        raw_thr.clamp(-1.0e12, 1.0e12)
                    } else {
                        0.0
                    };
                    self.predicate = SignalPredicate::FloatCmp {
                        op,
                        threshold: clean_thr,
                    };
                    self.direction_filter = None;
                }
                SignalOutputType::Enum => {
                    let mask = match self.predicate {
                        SignalPredicate::RegimeIn { mask } => mask & MarketRegime::ALL_VALID_MASK,
                        SignalPredicate::BoolIs(_) | SignalPredicate::FloatCmp { .. } => {
                            MarketRegime::Uptrend.bit()
                        }
                    };
                    self.predicate = SignalPredicate::RegimeIn { mask };
                    self.direction_filter = None;
                }
            }
        } else {
            // Unknown `catalog_id` from untrusted input: sanitize numeric payload & fail closed at eval.
            if let SignalPredicate::FloatCmp { threshold, .. } = &mut self.predicate {
                if !threshold.is_finite() {
                    *threshold = 0.0;
                } else {
                    *threshold = threshold.clamp(-1.0e12, 1.0e12);
                }
            }
            if let SignalPredicate::RegimeIn { mask } = &mut self.predicate {
                *mask &= MarketRegime::ALL_VALID_MASK;
            }
            self.direction_filter = None;
        }
    }

    #[must_use]
    pub fn short_summary(&self) -> String {
        let alias =
            find_catalog_entry(&self.catalog_id).map_or(self.catalog_id.as_str(), |e| e.ast_alias);
        match self.predicate {
            SignalPredicate::BoolIs(b) => match (b, self.direction_filter) {
                (true, Some(d)) => format!("{alias}[{}]", d.short_label()),
                (true, None) => alias.to_owned(),
                (false, _) => format!("!{alias}"),
            },
            SignalPredicate::FloatCmp { op, threshold } => {
                format!("{alias} {} {threshold:.1}", op.short_label())
            }
            SignalPredicate::RegimeIn { mask } => {
                let mut tags = Vec::new();
                for reg in MarketRegime::ALL_FILTERABLE {
                    if (mask & reg.bit()) != 0 {
                        tags.push(reg.short_label());
                    }
                }
                if tags.is_empty() {
                    format!("{alias} in ∅")
                } else {
                    format!("{alias} in [{}]", tags.join("|"))
                }
            }
        }
    }
}

/// Bounded group of [`SignalClause`] items (`<= MAX_CLAUSES_PER_GROUP`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SignalClauseGroup {
    pub intra_op: LogicalCombinator,
    pub clauses: Vec<SignalClause>,
}

impl SignalClauseGroup {
    pub fn sanitize(&mut self) {
        self.clauses.truncate(MAX_CLAUSES_PER_GROUP);
        for cl in &mut self.clauses {
            cl.sanitize();
        }
    }
}

/// Optional 4-family composite Technical Health / Confluence filter gate (`[-100, +100]`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConfluenceThresholdGate {
    pub enabled: bool,
    pub profile: ConfluenceWeightProfile,
    pub min_score: Option<f64>,
    pub max_score: Option<f64>,
    pub min_bullish_signals: u8,
    pub min_bearish_signals: u8,
}

impl Default for ConfluenceThresholdGate {
    fn default() -> Self {
        Self {
            enabled: false,
            profile: ConfluenceWeightProfile::Balanced,
            min_score: None,
            max_score: None,
            min_bullish_signals: 0,
            min_bearish_signals: 0,
        }
    }
}

impl ConfluenceThresholdGate {
    pub fn sanitize(&mut self) {
        self.min_score = self
            .min_score
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(-100.0, 100.0));
        self.max_score = self
            .max_score
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(-100.0, 100.0));
        if let (Some(lo), Some(hi)) = (self.min_score, self.max_score)
            && lo > hi
        {
            self.min_score = Some(hi);
            self.max_score = Some(lo);
        }
        let max_cnt = SIGNAL_CATALOG.len().min(u8::MAX as usize) as u8;
        self.min_bullish_signals = self.min_bullish_signals.min(max_cnt);
        self.min_bearish_signals = self.min_bearish_signals.min(max_cnt);
    }
}

/// Bounded 2-level rule leg (`long_entry`, `long_exit`, `short_entry`, or `short_exit`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DirectionalRuleLeg {
    pub enabled: bool,
    pub inter_group_op: LogicalCombinator,
    pub groups: Vec<SignalClauseGroup>,
    pub confluence_gate: ConfluenceThresholdGate,
}

impl DirectionalRuleLeg {
    pub fn sanitize(&mut self) {
        self.groups.truncate(MAX_RULE_GROUPS);
        for g in &mut self.groups {
            g.sanitize();
        }
        // Prevent vacuous truth on empty groups (`[].iter().all(...) == true`).
        self.groups.retain(|g| !g.clauses.is_empty());
        self.confluence_gate.sanitize();
    }

    #[must_use]
    pub fn clause_count(&self) -> usize {
        self.groups.iter().map(|g| g.clauses.len()).sum()
    }
}

/// Complete bounded, non-recursive user-authored Signal-Catalog Strategy Specification (`Milestone R16 / Wave 15`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomSignalRuleSpec {
    pub name: String,
    pub long_entry: DirectionalRuleLeg,
    pub long_exit: DirectionalRuleLeg,
    pub short_entry: DirectionalRuleLeg,
    pub short_exit: DirectionalRuleLeg,
}

impl Default for CustomSignalRuleSpec {
    fn default() -> Self {
        let mut spec = Self {
            name: "Confluence + MACD/BOS Rule".to_owned(),
            long_entry: DirectionalRuleLeg {
                enabled: true,
                inter_group_op: LogicalCombinator::AllAnd,
                groups: vec![SignalClauseGroup {
                    intra_op: LogicalCombinator::AnyOr,
                    clauses: vec![
                        SignalClause {
                            catalog_id: "technical.macd_bull_cross".to_owned(),
                            predicate: SignalPredicate::BoolIs(true),
                            direction_filter: None,
                        },
                        SignalClause {
                            catalog_id: "structure.swing_bos".to_owned(),
                            predicate: SignalPredicate::BoolIs(true),
                            direction_filter: Some(SignalDirection::Bullish),
                        },
                        SignalClause {
                            catalog_id: "technical.rsi_oversold_cross".to_owned(),
                            predicate: SignalPredicate::BoolIs(true),
                            direction_filter: None,
                        },
                    ],
                }],
                confluence_gate: ConfluenceThresholdGate {
                    enabled: true,
                    profile: ConfluenceWeightProfile::Balanced,
                    min_score: Some(12.0),
                    max_score: None,
                    min_bullish_signals: 1,
                    min_bearish_signals: 0,
                },
            },
            long_exit: DirectionalRuleLeg {
                enabled: true,
                inter_group_op: LogicalCombinator::AnyOr,
                groups: vec![SignalClauseGroup {
                    intra_op: LogicalCombinator::AnyOr,
                    clauses: vec![
                        SignalClause {
                            catalog_id: "technical.macd_bear_cross".to_owned(),
                            predicate: SignalPredicate::BoolIs(true),
                            direction_filter: None,
                        },
                        SignalClause {
                            catalog_id: "health.technical_composite".to_owned(),
                            predicate: SignalPredicate::FloatCmp {
                                op: FloatCmpOp::CrossBelow,
                                threshold: -10.0,
                            },
                            direction_filter: None,
                        },
                    ],
                }],
                confluence_gate: ConfluenceThresholdGate::default(),
            },
            short_entry: DirectionalRuleLeg {
                enabled: true,
                inter_group_op: LogicalCombinator::AllAnd,
                groups: vec![SignalClauseGroup {
                    intra_op: LogicalCombinator::AnyOr,
                    clauses: vec![
                        SignalClause {
                            catalog_id: "technical.macd_bear_cross".to_owned(),
                            predicate: SignalPredicate::BoolIs(true),
                            direction_filter: None,
                        },
                        SignalClause {
                            catalog_id: "structure.swing_bos".to_owned(),
                            predicate: SignalPredicate::BoolIs(true),
                            direction_filter: Some(SignalDirection::Bearish),
                        },
                        SignalClause {
                            catalog_id: "technical.rsi_overbought_cross".to_owned(),
                            predicate: SignalPredicate::BoolIs(true),
                            direction_filter: None,
                        },
                    ],
                }],
                confluence_gate: ConfluenceThresholdGate {
                    enabled: true,
                    profile: ConfluenceWeightProfile::Balanced,
                    min_score: None,
                    max_score: Some(-12.0),
                    min_bullish_signals: 0,
                    min_bearish_signals: 1,
                },
            },
            short_exit: DirectionalRuleLeg {
                enabled: true,
                inter_group_op: LogicalCombinator::AnyOr,
                groups: vec![SignalClauseGroup {
                    intra_op: LogicalCombinator::AnyOr,
                    clauses: vec![
                        SignalClause {
                            catalog_id: "technical.macd_bull_cross".to_owned(),
                            predicate: SignalPredicate::BoolIs(true),
                            direction_filter: None,
                        },
                        SignalClause {
                            catalog_id: "health.technical_composite".to_owned(),
                            predicate: SignalPredicate::FloatCmp {
                                op: FloatCmpOp::CrossAbove,
                                threshold: 10.0,
                            },
                            direction_filter: None,
                        },
                    ],
                }],
                confluence_gate: ConfluenceThresholdGate::default(),
            },
        };
        spec.sanitize();
        spec
    }
}

impl CustomSignalRuleSpec {
    pub fn sanitize(&mut self) {
        self.name = self.name.trim().to_owned();
        truncate_utf8_bytes(&mut self.name, MAX_RULE_NAME_BYTES);
        if self.name.is_empty() {
            self.name = "Custom Signal Rule".to_owned();
        }
        self.long_entry.sanitize();
        self.long_exit.sanitize();
        self.short_entry.sanitize();
        self.short_exit.sanitize();
    }

    #[must_use]
    pub fn short_summary(&self) -> String {
        format!(
            "{} ({}LE/{}LX/{}SE/{}SX)",
            self.name,
            self.long_entry.clause_count(),
            self.long_exit.clause_count(),
            self.short_entry.clause_count(),
            self.short_exit.clause_count()
        )
    }
}

/// Evaluates a single [`SignalClause`] at `bar_index` with strict fail-closed `SignalQuality::Valid` gating:
/// any `!is_valid()` quality (`InsufficientHistory`, `InvalidVolume`, `ZeroBaseline`, `UnclosedTailBar`)
/// returns `false` — **including** `BoolIs(false)`!
#[must_use]
pub fn evaluate_signal_clause_at(
    clause: &SignalClause,
    matrix: &PrecomputedCatalogMatrix,
    bar_index: usize,
) -> bool {
    evaluate_signal_clause_at_with_profile(
        clause,
        matrix,
        bar_index,
        ConfluenceWeightProfile::Balanced,
    )
}

/// Evaluates a single [`SignalClause`] at `bar_index` using `profile` for `"health.technical_composite"`.
#[must_use]
pub fn evaluate_signal_clause_at_with_profile(
    clause: &SignalClause,
    matrix: &PrecomputedCatalogMatrix,
    bar_index: usize,
    profile: ConfluenceWeightProfile,
) -> bool {
    let Some(cat_idx) = catalog_entry_index(&clause.catalog_id) else {
        return false;
    };
    let Some(pt) = matrix.point_at_with_profile(cat_idx, bar_index, profile) else {
        return false;
    };
    if !pt.quality.is_valid() {
        return false;
    }

    match clause.predicate {
        SignalPredicate::BoolIs(expected) => {
            if pt.bool_value != Some(expected) {
                return false;
            }
            if expected
                && let Some(req_dir) = clause.direction_filter
                && pt.direction != Some(req_dir)
            {
                return false;
            }
            true
        }
        SignalPredicate::FloatCmp { op, threshold } => {
            if !threshold.is_finite() {
                return false;
            }
            let Some(curr) = pt.float_value.filter(|v| v.is_finite()) else {
                return false;
            };
            match op {
                FloatCmpOp::Gt => curr > threshold,
                FloatCmpOp::Gte => curr >= threshold,
                FloatCmpOp::Lt => curr < threshold,
                FloatCmpOp::Lte => curr <= threshold,
                FloatCmpOp::CrossAbove => {
                    if bar_index == 0 {
                        return false;
                    }
                    let Some(prev_pt) =
                        matrix.point_at_with_profile(cat_idx, bar_index - 1, profile)
                    else {
                        return false;
                    };
                    if !prev_pt.quality.is_valid() {
                        return false;
                    }
                    let Some(prev) = prev_pt.float_value.filter(|v| v.is_finite()) else {
                        return false;
                    };
                    prev <= threshold && curr > threshold
                }
                FloatCmpOp::CrossBelow => {
                    if bar_index == 0 {
                        return false;
                    }
                    let Some(prev_pt) =
                        matrix.point_at_with_profile(cat_idx, bar_index - 1, profile)
                    else {
                        return false;
                    };
                    if !prev_pt.quality.is_valid() {
                        return false;
                    }
                    let Some(prev) = prev_pt.float_value.filter(|v| v.is_finite()) else {
                        return false;
                    };
                    prev >= threshold && curr < threshold
                }
            }
        }
        SignalPredicate::RegimeIn { mask } => {
            let regime = matrix.regime_at(bar_index);
            let bit = regime.bit();
            bit != 0 && ((mask & MarketRegime::ALL_VALID_MASK) & bit) != 0
        }
    }
}

/// Evaluates a [`DirectionalRuleLeg`] at `bar_index` (`false` when disabled or completely empty).
#[must_use]
pub fn evaluate_rule_leg_at(
    leg: &DirectionalRuleLeg,
    matrix: &PrecomputedCatalogMatrix,
    bar_index: usize,
) -> bool {
    if !leg.enabled || leg.groups.is_empty() {
        return false;
    }
    let profile = leg.confluence_gate.profile;
    let eval_group =
        |group: &SignalClauseGroup| -> bool {
            if group.clauses.is_empty() {
                return false;
            }
            match group.intra_op {
                LogicalCombinator::AllAnd => group.clauses.iter().all(|cl| {
                    evaluate_signal_clause_at_with_profile(cl, matrix, bar_index, profile)
                }),
                LogicalCombinator::AnyOr => group.clauses.iter().any(|cl| {
                    evaluate_signal_clause_at_with_profile(cl, matrix, bar_index, profile)
                }),
            }
        };
    let groups_ok = match leg.inter_group_op {
        LogicalCombinator::AllAnd => leg.groups.iter().all(eval_group),
        LogicalCombinator::AnyOr => leg.groups.iter().any(eval_group),
    };
    if !groups_ok {
        return false;
    }

    if leg.confluence_gate.enabled {
        let Ok(score) = matrix.health_score_at(bar_index, leg.confluence_gate.profile) else {
            return false;
        };
        if !score.is_finite() {
            return false;
        }
        if let Some(min_s) = leg.confluence_gate.min_score
            && score < min_s
        {
            return false;
        }
        if let Some(max_s) = leg.confluence_gate.max_score
            && score > max_s
        {
            return false;
        }
        let (bull_cnt, bear_cnt) = matrix.counts_at(bar_index, leg.confluence_gate.profile);
        if bull_cnt < leg.confluence_gate.min_bullish_signals {
            return false;
        }
        if bear_cnt < leg.confluence_gate.min_bearish_signals {
            return false;
        }
    }

    true
}

/// Evaluates `(long_entry, short_entry, long_exit, short_exit)` for `spec` at `bar_index`.
#[must_use]
pub fn evaluate_custom_rules_at_bar(
    spec: &CustomSignalRuleSpec,
    matrix: &PrecomputedCatalogMatrix,
    bar_index: usize,
) -> (bool, bool, bool, bool) {
    if bar_index >= matrix.bar_count {
        return (false, false, false, false);
    }
    (
        evaluate_rule_leg_at(&spec.long_entry, matrix, bar_index),
        evaluate_rule_leg_at(&spec.short_entry, matrix, bar_index),
        evaluate_rule_leg_at(&spec.long_exit, matrix, bar_index),
        evaluate_rule_leg_at(&spec.short_exit, matrix, bar_index),
    )
}

/// Counts causal bar matches `(long_entries, short_entries, long_exits, short_exits)` across `matrix`
/// (starting at `bar_index >= 1`, matching `evaluate_preset_signals_at_bar`).
#[must_use]
pub fn count_custom_rule_matches(
    spec: &CustomSignalRuleSpec,
    matrix: &PrecomputedCatalogMatrix,
) -> (usize, usize, usize, usize) {
    let mut le = 0_usize;
    let mut se = 0_usize;
    let mut lx = 0_usize;
    let mut sx = 0_usize;
    for i in 1..matrix.bar_count {
        let (b_en, s_en, l_ex, s_ex) = evaluate_custom_rules_at_bar(spec, matrix, i);
        if b_en {
            le += 1;
        }
        if s_en {
            se += 1;
        }
        if l_ex {
            lx += 1;
        }
        if s_ex {
            sx += 1;
        }
    }
    (le, se, lx, sx)
}

/// Complete deterministic configuration for a backtest or sweep execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BacktestConfig {
    pub preset: StrategyPresetKind,
    pub params: StrategyParams,
    pub custom_rules: CustomSignalRuleSpec,
    pub direction_mode: StrategyDirectionMode,
    pub sizing: PositionSizingMode,
    pub risk: StopTakeConfig,
    pub initial_cash: f64,
    pub commission_bps: f64,
    /// Optional sell-side securities tax in bps (`10.0` = `0.10%` for Vietnam spot equities).
    pub tax_sell_bps: f64,
    pub slippage_bps: f64,
    pub max_leverage: f64,
    /// Discrete lot-size step (`0.0` = fractional allowed; `1.0` = whole shares; `100.0` = HOSE board lot).
    pub lot_step: f64,
    /// Optional In-Sample split ratio (`0.50..=0.90`, e.g. `Some(0.70)` = `70% IS / 30% OOS`).
    pub in_sample_split_pct: Option<f64>,
    /// Enforces Vietnam exchange microstructure (`HOSE ±7% / HNX ±10% / UPCOM ±15%` locked ceiling/floor,
    /// `10/50/100đ` tick ladder, and historical `T+3` pre-`2022-08-29` / `T+2` post-`2022-08-29` settlement).
    #[serde(default)]
    pub enforce_vn_microstructure: bool,
    /// Minimum causal 20-bar average volume required to open a position (`0.0` = disabled; `10_000.0` for QMV VN).
    #[serde(default)]
    pub min_entry_avg_vol_20: f64,
    /// Optional shared set of UTC day indices (`timestamp.div_euclid(86_400)`) where `VNINDEX` is NOT in `Downtrend`.
    #[serde(skip)]
    pub benchmark_non_downtrend_days: Option<Arc<BTreeSet<i64>>>,
    /// Optional shared set of UTC day indices (`timestamp.div_euclid(86_400)`) where the symbol belongs to the
    /// active `PIT` money-tier scope (`DT1/DT2`); leaving this set triggers `UniverseRemoval` at the next open.
    #[serde(skip)]
    pub pit_active_tier_days: Option<Arc<BTreeSet<i64>>>,
    /// Optional shared set of UTC day indices (`timestamp.div_euclid(86_400)`) eligible to fill an open buy order
    /// (`PIT` money-tier scope + `PIT BCTC` solvency at `Open[fill_bar]`).
    #[serde(skip)]
    pub pit_fill_open_days: Option<Arc<BTreeSet<i64>>>,
    /// `v3.2.1` Hard Money-Tier Domain Gate (`§5.1.5`): blocks automated Long entries on `DT3` speculative tickers
    /// and restricts `S2 Safe Bottom` strictly to `DT1` institutional leaders when `lookup_qmv_profile` resolves.
    #[serde(default)]
    pub enforce_qmv_tier_domain_gate: bool,
    /// Optional raw `1D unadjusted` candles (`#[serde(skip)]`) supplying authentic nominal VND turnover to `Sumi Native BB v4.1` and daily tick/band quantization.
    #[serde(skip)]
    pub raw_unadjusted_candles: Option<Arc<Vec<crate::model::Candle>>>,
    /// Optional `HOSE:VNINDEX` benchmark candles (`#[serde(skip)]`) supplying causal `VNINDEX >= SMA50` & `RS(20)` to `SumiV4PaFlipzoneVp`.
    #[serde(skip)]
    pub benchmark_candles: Option<Arc<Vec<crate::model::Candle>>>,
}

impl Default for BacktestConfig {
    fn default() -> Self {
        Self {
            preset: StrategyPresetKind::SmaEmaTrendCross,
            params: StrategyParams::default(),
            custom_rules: CustomSignalRuleSpec::default(),
            direction_mode: StrategyDirectionMode::LongOnly,
            sizing: PositionSizingMode::PercentEquity(95.0),
            risk: StopTakeConfig::default(),
            initial_cash: 100_000.0,
            commission_bps: 10.0,
            tax_sell_bps: 0.0,
            slippage_bps: 5.0,
            max_leverage: 1.0,
            lot_step: 0.0,
            in_sample_split_pct: Some(0.70),
            enforce_vn_microstructure: false,
            min_entry_avg_vol_20: 0.0,
            benchmark_non_downtrend_days: None,
            pit_active_tier_days: None,
            pit_fill_open_days: None,
            enforce_qmv_tier_domain_gate: false,
            raw_unadjusted_candles: None,
            benchmark_candles: None,
        }
    }
}

impl BacktestConfig {
    pub fn sanitize(&mut self) {
        self.params.sanitize();
        self.custom_rules.sanitize();
        self.sizing.sanitize();
        self.risk.sanitize();

        if !self.initial_cash.is_finite() {
            self.initial_cash = 100_000.0;
        }
        self.initial_cash = self.initial_cash.clamp(100.0, 1.0e12);

        if !self.commission_bps.is_finite() {
            self.commission_bps = 10.0;
        }
        self.commission_bps = self.commission_bps.clamp(0.0, 500.0);

        if !self.tax_sell_bps.is_finite() {
            self.tax_sell_bps = 0.0;
        }
        self.tax_sell_bps = self.tax_sell_bps.clamp(0.0, 500.0);

        if !self.slippage_bps.is_finite() {
            self.slippage_bps = 5.0;
        }
        self.slippage_bps = self.slippage_bps.clamp(0.0, 500.0);

        if !self.max_leverage.is_finite() {
            self.max_leverage = 1.0;
        }
        self.max_leverage = self.max_leverage.clamp(0.1, 20.0);

        if !self.lot_step.is_finite() || self.lot_step < 1.0 {
            self.lot_step = 0.0;
        } else {
            self.lot_step = self.lot_step.floor().min(100_000.0);
        }

        self.in_sample_split_pct = self
            .in_sample_split_pct
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.50, 0.90));
        if !self.min_entry_avg_vol_20.is_finite() || self.min_entry_avg_vol_20 < 0.0 {
            self.min_entry_avg_vol_20 = 0.0;
        }
    }

    #[must_use]
    pub fn param_summary(&self) -> String {
        if self.preset == StrategyPresetKind::CustomSignalRules {
            self.custom_rules.short_summary()
        } else {
            self.params.summary_for_preset(self.preset)
        }
    }

    /// Builds a doctrinally calibrated Vietnam-market configuration for any of the 11 Unified
    /// QMV × Medio × Nukida playbooks (`S1..S11`):
    /// - Removes artificial fixed `12%` TP caps (`take_profit_pct = None`) so secular compounders run.
    /// - Enables QMV 3-tranche capital scaling (`max_pyramiding = 3`) & `Cut 1/2` support rescue.
    /// - Applies realistic Vietnam spot friction (`15 bps` commission, `10 bps` sell tax, `T+2`, `100`-share lot)
    ///   and structural trailing stops (`MA50 / Kijun(18) / max(Medio Keylevel, 2/3 Wave)`).
    #[must_use]
    pub fn for_qmv_playbook(preset: StrategyPresetKind, initial_cash: f64) -> Self {
        let mut cfg = Self {
            preset,
            initial_cash,
            commission_bps: 15.0,
            tax_sell_bps: 10.0,
            slippage_bps: 10.0,
            lot_step: 100.0,
            enforce_vn_microstructure: true,
            enforce_qmv_tier_domain_gate: true,
            min_entry_avg_vol_20: 10_000.0,
            ..Self::default()
        };
        cfg.risk.take_profit_pct = None;
        cfg.risk.take_profit_rr_mult = None;
        cfg.risk.max_holding_bars = None;
        cfg.risk.min_holding_bars = 2;
        cfg.risk.max_pyramiding = 3;
        cfg.risk.cut_half_rescue_on_support_break = true;
        cfg.risk.qmv_wave_trailing_2_3 = true;
        cfg.risk.stop_loss_pct = Some(8.0);
        cfg.risk.min_pretrade_rr = Some(1.0);

        match preset {
            StrategyPresetKind::QmvSupportVpa => {
                cfg.risk.support_stop_lookback = Some(20);
                cfg.risk.trailing_ma_period = Some(50);
                cfg.risk.hybrid_core_trend_half = true;
            }
            StrategyPresetKind::QmvSafeBottomDiv => {
                cfg.risk.stop_loss_pct = Some(9.0);
                cfg.risk.support_stop_lookback = Some(15);
                cfg.risk.trailing_ma_period = Some(50);
                cfg.risk.hybrid_core_trend_half = true;
            }
            StrategyPresetKind::QmvIchimokuV7 => {
                cfg.risk.stop_loss_pct = Some(8.5);
                cfg.risk.trailing_ma_period = Some(50);
                cfg.risk.hybrid_core_trend_half = true;
                cfg.risk.medio_keylevel_trailing = false;
            }
            StrategyPresetKind::QmvDualCycleFlow => {
                cfg.risk.stop_loss_pct = Some(8.0);
                cfg.risk.trailing_ma_period = Some(50);
                cfg.risk.hybrid_core_trend_half = true;
            }
            StrategyPresetKind::QmvCongestionBreakout => {
                cfg.risk.stop_loss_pct = Some(8.0);
                cfg.risk.support_stop_lookback = Some(15);
                cfg.risk.trailing_ma_period = Some(50);
                cfg.risk.hybrid_core_trend_half = true;
                cfg.risk.max_entry_gap_up_pct = Some(1.5);
                cfg.risk.limit_retest_touch_bars = 3;
                cfg.risk.setup_time_stop_bars = Some(5);
                cfg.risk.min_pretrade_rr = Some(1.0);
            }
            StrategyPresetKind::QmvMultiGateConfluence => {
                cfg.risk.stop_loss_pct = Some(8.0);
                cfg.risk.support_stop_lookback = Some(20);
                cfg.risk.trailing_ma_period = Some(50);
                cfg.risk.hybrid_core_trend_half = true;
            }
            StrategyPresetKind::SumiV4PaFlipzoneVp => {
                cfg.params.v4_dry_rvol_max = 0.75;
                cfg.params.v4_bo_rvol_min = 1.25;
                cfg.params.v4_use_vp_rr_and_exhaustion_veto = true;
                cfg.risk.stop_loss_pct = Some(6.0);
                cfg.risk.max_pyramiding = 1;
                cfg.risk.cut_half_rescue_on_support_break = false;
                cfg.risk.trailing_ma_period = Some(50);
                cfg.risk.qmv_wave_trailing_2_3 = true;
                cfg.risk.hybrid_core_trend_half = true;
                cfg.risk.setup_time_stop_bars = Some(5);
                cfg.risk.min_pretrade_rr = None;
                cfg.risk.medio_keylevel_trailing = false;
            }
            StrategyPresetKind::QmvTrendPullbackBb15 => {
                cfg.risk.stop_loss_pct = Some(8.0);
                cfg.risk.trailing_ma_period = Some(50);
                cfg.risk.hybrid_core_trend_half = true;
                cfg.risk.medio_keylevel_trailing = false;
            }
            StrategyPresetKind::QmvBreakoutRetest2A2 => {
                cfg.risk.stop_loss_pct = Some(8.0);
                cfg.risk.support_stop_lookback = Some(20);
                cfg.risk.trailing_ma_period = Some(50);
                cfg.risk.hybrid_core_trend_half = true;
                cfg.risk.max_entry_gap_up_pct = Some(1.5);
                cfg.risk.limit_retest_touch_bars = 3;
                cfg.risk.medio_keylevel_trailing = false;
            }
            StrategyPresetKind::PaMedioPullbackChoch => {
                cfg.risk.stop_loss_pct = Some(8.0);
                cfg.risk.trailing_ma_period = Some(50);
                cfg.risk.hybrid_core_trend_half = true;
                cfg.risk.medio_keylevel_trailing = false;
            }
            StrategyPresetKind::UnifiedTamHop123Bo => {
                cfg.risk.stop_loss_pct = Some(8.0);
                cfg.risk.trailing_ma_period = Some(50);
                cfg.risk.hybrid_core_trend_half = true;
                cfg.risk.max_entry_gap_up_pct = Some(1.5);
                cfg.risk.limit_retest_touch_bars = 3;
                cfg.risk.medio_keylevel_trailing = false;
                cfg.risk.setup_time_stop_bars = Some(5);
                cfg.risk.min_pretrade_rr = Some(1.0);
            }
            StrategyPresetKind::PaTwoWayDerivatives => {
                cfg.risk.stop_loss_pct = Some(7.0);
                cfg.risk.medio_keylevel_trailing = true;
                cfg.risk.auto_breakeven_at_1r = true;
                cfg.risk.min_pretrade_rr = Some(1.0);
            }
            _ => {}
        }
        cfg.sanitize();
        cfg
    }

    /// Builds the standardized **Canonical Single-Lot Exit Harness** (`sumi-lab` Entry-Attribution Arena):
    /// - Single lot (`max_pyramiding = 1`, no 3-tranche scale-in or `Cut 1/2` rescue, no `2/3-wave` or `1.5%` ATO gap gate).
    /// - Vietnam historical settlement (`T+3` pre-`2022-08-29` -> `T+2` post-`2022-08-29`, `100`-share board lot,
    ///   `15 bps` commission, `10 bps` sell tax, ceiling/floor locks).
    /// - Uniform protective exit across ALL presets & single indicators: `SL -8%`, `Trailing SMA(50)`, `Time-stop T+5`,
    ///   with `suppress_signal_exits = true` and `enforce_qmv_tier_domain_gate = false` (governed by historical `PIT`).
    #[must_use]
    pub fn for_canonical_single_lot_exit(preset: StrategyPresetKind, initial_cash: f64) -> Self {
        let mut cfg = Self {
            preset,
            initial_cash,
            commission_bps: 15.0,
            tax_sell_bps: 10.0,
            slippage_bps: 5.0,
            lot_step: 100.0,
            in_sample_split_pct: None,
            enforce_vn_microstructure: true,
            enforce_qmv_tier_domain_gate: false,
            min_entry_avg_vol_20: 10_000.0,
            ..Self::default()
        };
        cfg.risk.stop_loss_pct = Some(8.0);
        cfg.risk.stop_loss_atr_mult = None;
        cfg.risk.take_profit_pct = None;
        cfg.risk.take_profit_rr_mult = None;
        cfg.risk.trailing_stop_atr_mult = None;
        cfg.risk.max_holding_bars = None;
        cfg.risk.min_holding_bars = 2;
        cfg.risk.support_stop_lookback = None;
        cfg.risk.qmv_wave_trailing_2_3 = false;
        cfg.risk.max_pyramiding = 1;
        cfg.risk.scale_out_pct = None;
        cfg.risk.tp1_pct = None;
        cfg.risk.trailing_ma_period = Some(50);
        cfg.risk.trailing_kijun_period = None;
        cfg.risk.min_pretrade_rr = None;
        cfg.risk.setup_time_stop_bars = Some(5);
        cfg.risk.cut_half_rescue_on_support_break = false;
        cfg.risk.medio_keylevel_trailing = false;
        cfg.risk.auto_breakeven_at_1r = false;
        cfg.risk.hybrid_core_trend_half = false;
        cfg.risk.max_entry_gap_up_pct = None;
        cfg.risk.limit_retest_touch_bars = 0;
        cfg.risk.suppress_signal_exits = true;
        cfg.sanitize();
        cfg
    }
}

/// Objective metric used to rank deterministic parameter sweep variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SweepRankingMetric {
    #[default]
    TotalReturnPct,
    SharpeRatio,
    ProfitFactor,
    CalmarRatio,
}

impl SweepRankingMetric {
    pub const ALL: [Self; 4] = [
        Self::TotalReturnPct,
        Self::SharpeRatio,
        Self::ProfitFactor,
        Self::CalmarRatio,
    ];

    #[inline]
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::TotalReturnPct => "Return%",
            Self::SharpeRatio => "Sharpe",
            Self::ProfitFactor => "PF",
            Self::CalmarRatio => "Calmar",
        }
    }
}

/// Builds a deterministic, domain-curated 12-variant 2D parameter sweep grid around `base`.
#[must_use]
pub fn build_preset_sweep_configs(base: &BacktestConfig) -> Vec<(String, BacktestConfig)> {
    let mut clean_base = base.clone();
    clean_base.sanitize();
    let mut out = Vec::with_capacity(12);

    match clean_base.preset {
        StrategyPresetKind::SmaEmaTrendCross => {
            for &fast in &[10_usize, 15, 20, 30] {
                for &slow in &[40_usize, 50, 80] {
                    if fast < slow {
                        let mut cfg = clean_base.clone();
                        cfg.params.fast_sma = fast;
                        cfg.params.slow_ema = slow;
                        cfg.sanitize();
                        out.push((format!("SMA({fast})/EMA({slow})"), cfg));
                    }
                }
            }
        }
        StrategyPresetKind::RsiMeanReversion => {
            for &period in &[7_usize, 14, 21] {
                for &(os, ob) in &[
                    (25.0_f64, 75.0_f64),
                    (30.0, 70.0),
                    (35.0, 65.0),
                    (28.0, 72.0),
                ] {
                    let mut cfg = clean_base.clone();
                    cfg.params.rsi_period = period;
                    cfg.params.rsi_oversold = os;
                    cfg.params.rsi_overbought = ob;
                    cfg.sanitize();
                    out.push((format!("RSI({period}) {os:.0}/{ob:.0}"), cfg));
                }
            }
        }
        StrategyPresetKind::MacdMomentum => {
            for &(fast, slow, sig) in &[(8_usize, 21_usize, 5_usize), (12, 26, 9), (16, 34, 9)] {
                for &trend in &[0_usize, 34, 50, 100] {
                    let mut cfg = clean_base.clone();
                    cfg.params.macd_fast = fast;
                    cfg.params.macd_slow = slow;
                    cfg.params.macd_signal = sig;
                    cfg.params.macd_trend_ema = trend;
                    cfg.sanitize();
                    let label = if trend == 0 {
                        format!("MACD({fast},{slow},{sig}) NoEMA")
                    } else {
                        format!("MACD({fast},{slow},{sig})+E{trend}")
                    };
                    out.push((label, cfg));
                }
            }
        }
        StrategyPresetKind::BollingerSqueezeBreakout => {
            for &period in &[15_usize, 20, 30] {
                for &(mult, bw) in &[(1.8_f64, 10.0_f64), (2.0, 12.0), (2.0, 16.0), (2.2, 14.0)] {
                    let mut cfg = clean_base.clone();
                    cfg.params.bb_period = period;
                    cfg.params.bb_std_mult = mult;
                    cfg.params.max_squeeze_bw_pct = bw;
                    cfg.sanitize();
                    out.push((format!("BB({period},{mult:.1})<={bw:.0}%"), cfg));
                }
            }
        }
        StrategyPresetKind::DonchianAtrBreakout => {
            for &entry_p in &[15_usize, 20, 30, 45] {
                for &exit_p in &[8_usize, 10, 15] {
                    let mut cfg = clean_base.clone();
                    cfg.params.donchian_entry_period = entry_p;
                    cfg.params.donchian_exit_period = exit_p;
                    cfg.sanitize();
                    out.push((format!("Donchian({entry_p}/{exit_p})"), cfg));
                }
            }
        }
        StrategyPresetKind::RsiBollingerConfluence => {
            for &rsi_p in &[10_usize, 14, 21] {
                for &(buy_lvl, sell_lvl, std_m) in &[
                    (32.0_f64, 68.0_f64, 2.0_f64),
                    (38.0, 62.0, 2.0),
                    (40.0, 60.0, 1.8),
                    (35.0, 65.0, 2.2),
                ] {
                    let mut cfg = clean_base.clone();
                    cfg.params.rsi_period = rsi_p;
                    cfg.params.rsi_confluence_buy = buy_lvl;
                    cfg.params.rsi_confluence_sell = sell_lvl;
                    cfg.params.bb_std_mult = std_m;
                    cfg.sanitize();
                    out.push((
                        format!("R{rsi_p}({buy_lvl:.0}/{sell_lvl:.0})+BB({std_m:.1})"),
                        cfg,
                    ));
                }
            }
        }
        StrategyPresetKind::CustomSignalRules => {
            let gates: [(&str, Option<(ConfluenceWeightProfile, f64)>); 4] = [
                ("BaseGate", None),
                (
                    "ConfBal>=10",
                    Some((ConfluenceWeightProfile::Balanced, 10.0)),
                ),
                (
                    "ConfBal>=25",
                    Some((ConfluenceWeightProfile::Balanced, 25.0)),
                ),
                (
                    "ConfTrd>=20",
                    Some((ConfluenceWeightProfile::TrendFocused, 20.0)),
                ),
            ];
            let risks: [(&str, Option<(f64, f64)>); 3] = [
                ("BaseSL/TP", None),
                ("SL3.5/TP9", Some((3.5, 9.0))),
                ("SL6.5/TP16", Some((6.5, 16.0))),
            ];
            for (g_lbl, gate_override) in gates {
                for (r_lbl, risk_override) in risks {
                    let mut cfg = clean_base.clone();
                    if let Some((prof, thr)) = gate_override {
                        if cfg.custom_rules.long_entry.enabled {
                            cfg.custom_rules.long_entry.confluence_gate.enabled = true;
                            cfg.custom_rules.long_entry.confluence_gate.profile = prof;
                            cfg.custom_rules.long_entry.confluence_gate.min_score = Some(thr);
                            cfg.custom_rules.long_entry.confluence_gate.max_score = None;
                        }
                        if cfg.custom_rules.short_entry.enabled {
                            cfg.custom_rules.short_entry.confluence_gate.enabled = true;
                            cfg.custom_rules.short_entry.confluence_gate.profile = prof;
                            cfg.custom_rules.short_entry.confluence_gate.min_score = None;
                            cfg.custom_rules.short_entry.confluence_gate.max_score = Some(-thr);
                        }
                    }
                    if let Some((sl_pct, tp_pct)) = risk_override {
                        cfg.risk.stop_loss_pct = Some(sl_pct);
                        cfg.risk.take_profit_pct = Some(tp_pct);
                    }
                    cfg.sanitize();
                    out.push((format!("{g_lbl}·{r_lbl}"), cfg));
                }
            }
        }
        StrategyPresetKind::QmvSupportVpa => {
            for &sup_w in &[15_usize, 20, 40] {
                for &rv in &[1.15_f64, 1.35] {
                    for &tm in &[0_u8, 1] {
                        let mut cfg = clean_base.clone();
                        cfg.params.qmv_support_window = sup_w;
                        cfg.params.qmv_rvol_confirm = rv;
                        cfg.params.qmv_trail_mode = tm;
                        cfg.risk.support_stop_lookback = Some(sup_w.min(25));
                        cfg.risk.qmv_wave_trailing_2_3 = tm == 0;
                        cfg.risk.stop_loss_pct = Some(8.0);
                        cfg.risk.take_profit_pct = None;
                        cfg.risk.max_holding_bars = None;
                        cfg.sanitize();
                        out.push((cfg.param_summary(), cfg));
                    }
                }
            }
        }
        StrategyPresetKind::QmvSafeBottomDiv => {
            for &osc in &[0_u8, 1, 2, 3] {
                for &(cfm, sl) in &[(0_u8, 8.5_f64), (1, 8.5), (1, 7.5)] {
                    let mut cfg = clean_base.clone();
                    cfg.params.qmv_div_osc = osc;
                    cfg.params.qmv_confirm_mode = cfm;
                    cfg.risk.support_stop_lookback = Some(15);
                    cfg.risk.qmv_wave_trailing_2_3 = true;
                    cfg.risk.trailing_ma_period = Some(50);
                    cfg.risk.max_pyramiding = cfg.risk.max_pyramiding.max(3);
                    cfg.risk.cut_half_rescue_on_support_break = true;
                    cfg.risk.stop_loss_pct = Some(sl);
                    cfg.risk.take_profit_pct = None;
                    cfg.risk.max_holding_bars = None;
                    cfg.sanitize();
                    out.push((format!("{}·SL{sl:.1}", cfg.param_summary()), cfg));
                }
            }
        }
        StrategyPresetKind::QmvIchimokuV7 => {
            for &variant in &[0_u8, 1, 2] {
                for &rv in &[1.0_f64, 1.25] {
                    for &tm in &[0_u8, 1] {
                        let mut cfg = clean_base.clone();
                        cfg.params.qmv_ichi_variant = variant;
                        cfg.params.qmv_rvol_confirm = rv;
                        cfg.params.qmv_trail_mode = tm;
                        cfg.risk.support_stop_lookback = Some(18);
                        cfg.risk.qmv_wave_trailing_2_3 = tm == 0;
                        cfg.risk.stop_loss_pct = Some(8.5);
                        cfg.risk.take_profit_pct = None;
                        cfg.risk.max_holding_bars = None;
                        cfg.sanitize();
                        out.push((format!("{}·T{tm}", cfg.param_summary()), cfg));
                    }
                }
            }
        }
        StrategyPresetKind::QmvDualCycleFlow => {
            for &hp in &[0_u8, 1, 2] {
                for &(lo_z, hi_z) in &[
                    (22.0_f64, 80.0_f64),
                    (25.0, 78.0),
                    (30.0, 75.0),
                    (35.0, 72.0),
                ] {
                    let mut cfg = clean_base.clone();
                    cfg.params.qmv_flow_horizon_pair = hp;
                    cfg.params.qmv_flow_low_zone = lo_z;
                    cfg.params.qmv_flow_high_zone = hi_z;
                    cfg.risk.support_stop_lookback = Some(15);
                    cfg.risk.qmv_wave_trailing_2_3 = true;
                    cfg.risk.stop_loss_pct = Some(7.5);
                    cfg.risk.take_profit_pct = None;
                    cfg.risk.max_holding_bars = None;
                    cfg.sanitize();
                    out.push((cfg.param_summary(), cfg));
                }
            }
        }
        StrategyPresetKind::QmvCongestionBreakout => {
            for &bw in &[8.0_f64, 10.0, 12.0, 15.0] {
                for &rv in &[1.2_f64, 1.5, 1.9] {
                    let mut cfg = clean_base.clone();
                    cfg.params.max_squeeze_bw_pct = bw;
                    cfg.params.qmv_rvol_confirm = rv;
                    cfg.risk.support_stop_lookback = Some(15);
                    cfg.risk.qmv_wave_trailing_2_3 = true;
                    cfg.risk.stop_loss_pct = Some(8.0);
                    cfg.risk.take_profit_pct = None;
                    cfg.risk.max_holding_bars = None;
                    cfg.sanitize();
                    out.push((cfg.param_summary(), cfg));
                }
            }
        }
        StrategyPresetKind::QmvMultiGateConfluence => {
            for &vgate in &[true, false] {
                for &(pillars, rv) in &[(3_u8, 1.15_f64), (3, 1.35), (4, 1.15)] {
                    for &tm in &[0_u8, 1] {
                        let mut cfg = clean_base.clone();
                        cfg.params.qmv_use_vnindex_gate = vgate;
                        cfg.params.qmv_min_pillars = pillars;
                        cfg.params.qmv_rvol_confirm = rv;
                        cfg.params.qmv_trail_mode = tm;
                        if tm == 0 {
                            cfg.risk.support_stop_lookback = Some(20);
                            cfg.risk.qmv_wave_trailing_2_3 = true;
                            cfg.risk.stop_loss_pct = Some(8.0);
                            cfg.risk.take_profit_pct = None;
                        } else {
                            cfg.risk.support_stop_lookback = None;
                            cfg.risk.qmv_wave_trailing_2_3 = false;
                            cfg.risk.stop_loss_pct = Some(7.0);
                            cfg.risk.take_profit_pct = None;
                        }
                        cfg.risk.max_holding_bars = None;
                        cfg.sanitize();
                        out.push((format!("{}·RV{rv:.2}", cfg.param_summary()), cfg));
                    }
                }
            }
        }
        StrategyPresetKind::SumiV4PaFlipzoneVp => {
            for &dry_rv in &[0.72_f64, 0.75] {
                for &bo_rv in &[1.20_f64, 1.25] {
                    for &sl in &[6.0_f64, 7.0, 8.0] {
                        let mut cfg = clean_base.clone();
                        cfg.params.v4_dry_rvol_max = dry_rv;
                        cfg.params.v4_bo_rvol_min = bo_rv;
                        cfg.risk.stop_loss_pct = Some(sl);
                        cfg.risk.take_profit_pct = None;
                        cfg.risk.max_holding_bars = None;
                        cfg.risk.max_pyramiding = 1;
                        cfg.risk.cut_half_rescue_on_support_break = false;
                        cfg.risk.trailing_ma_period = Some(50);
                        cfg.risk.qmv_wave_trailing_2_3 = true;
                        cfg.risk.hybrid_core_trend_half = true;
                        cfg.risk.setup_time_stop_bars = Some(5);
                        cfg.risk.min_pretrade_rr = None;
                        cfg.risk.medio_keylevel_trailing = false;
                        cfg.sanitize();
                        out.push((format!("{}·SL{sl:.1}", cfg.param_summary()), cfg));
                    }
                }
            }
        }
        StrategyPresetKind::QmvTrendPullbackBb15
        | StrategyPresetKind::QmvBreakoutRetest2A2
        | StrategyPresetKind::PaMedioPullbackChoch
        | StrategyPresetKind::UnifiedTamHop123Bo
        | StrategyPresetKind::PaTwoWayDerivatives => {
            for &rv in &[1.00_f64, 1.15, 1.30, 1.50] {
                for &(sl, trail_kl) in &[(6.5_f64, true), (8.0, true), (7.5, false)] {
                    let mut cfg = clean_base.clone();
                    cfg.params.qmv_rvol_confirm = rv;
                    cfg.risk.stop_loss_pct = Some(sl);
                    cfg.risk.take_profit_pct = None;
                    cfg.risk.max_holding_bars = None;
                    cfg.risk.max_pyramiding = cfg.risk.max_pyramiding.max(3);
                    cfg.risk.cut_half_rescue_on_support_break = true;
                    cfg.risk.medio_keylevel_trailing = trail_kl;
                    cfg.risk.qmv_wave_trailing_2_3 = true;
                    cfg.risk.auto_breakeven_at_1r =
                        clean_base.preset == StrategyPresetKind::PaTwoWayDerivatives;
                    cfg.sanitize();
                    out.push((
                        format!("{}·SL{sl:.1}·KL={trail_kl}", cfg.param_summary()),
                        cfg,
                    ));
                }
            }
        }
    }

    out.truncate(MAX_SWEEP_VARIANTS);
    out
}

/// Strictly causal $O(1)$ detector for a Liquidity Sweep of nearest prior swing high/low
/// followed by a confirmed Nukida `123BO` breakout at `breakout_idx` (`Mũi A Dial 3`).
pub(crate) fn detect_causal_liquidity_sweep_before_123bo(
    candles: &[crate::model::Candle],
    bo: &crate::indicators::Nukida123BoPattern,
    breakout_idx: usize,
) -> bool {
    if breakout_idx >= candles.len() || bo.p1_idx >= breakout_idx || bo.p1_prime_idx >= breakout_idx
    {
        return false;
    }
    let struct_start = bo.p1_idx.saturating_sub(8);
    let prior_end = struct_start;
    let prior_start = prior_end.saturating_sub(35);
    match bo.direction {
        crate::indicators::NukidaDirection::Long => {
            let recent_trough = candles[struct_start..=bo.p1_prime_idx]
                .iter()
                .map(|c| c.low)
                .fold(f64::INFINITY, f64::min);
            let external_sweep = if prior_start < prior_end {
                let prior_swing_low = candles[prior_start..prior_end]
                    .iter()
                    .map(|c| c.low)
                    .fold(f64::INFINITY, f64::min);
                prior_swing_low.is_finite()
                    && recent_trough < prior_swing_low
                    && candles[breakout_idx].close > prior_swing_low
            } else {
                false
            };
            let internal_sweep = if struct_start < bo.p1_idx {
                let pre_p1_low = candles[struct_start..bo.p1_idx]
                    .iter()
                    .map(|c| c.low)
                    .fold(f64::INFINITY, f64::min);
                pre_p1_low.is_finite()
                    && bo.p1_prime_price < pre_p1_low
                    && candles[bo.p1_prime_idx].close >= pre_p1_low
            } else {
                false
            };
            external_sweep || internal_sweep
        }
        crate::indicators::NukidaDirection::Short => {
            let recent_peak = candles[struct_start..=bo.p1_prime_idx]
                .iter()
                .map(|c| c.high)
                .fold(f64::NEG_INFINITY, f64::max);
            let external_sweep = if prior_start < prior_end {
                let prior_swing_high = candles[prior_start..prior_end]
                    .iter()
                    .map(|c| c.high)
                    .fold(f64::NEG_INFINITY, f64::max);
                prior_swing_high.is_finite()
                    && recent_peak > prior_swing_high
                    && candles[breakout_idx].close < prior_swing_high
            } else {
                false
            };
            let internal_sweep = if struct_start < bo.p1_idx {
                let pre_p1_high = candles[struct_start..bo.p1_idx]
                    .iter()
                    .map(|c| c.high)
                    .fold(f64::NEG_INFINITY, f64::max);
                pre_p1_high.is_finite()
                    && bo.p1_prime_price > pre_p1_high
                    && candles[bo.p1_prime_idx].close <= pre_p1_high
            } else {
                false
            };
            external_sweep || internal_sweep
        }
    }
}
