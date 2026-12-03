//! `QMV_SMART_MONEY_CYCLE` — Causal `0..8` Smart Money Cycle Node State Machine, 3 Sentiment Phases,
//! and 5 `Cáo–Thỏ` Behavioral Phases (`Milestone M2`).
//!
//! Strictly distinguishes **`Hộp 2` (`Node2Reaccum` — Re-accumulation in Uptrend)** from
//! **`Hộp 7` (`Node7Redistrib` — Redistribution bounce AFTER `Node6Breakdown`)**.

use serde::{Deserialize, Serialize};

use crate::indicators::moving_averages::{compute_ema_slices, compute_sma_slices};
use crate::indicators::oscillators::compute_atr;
use crate::model::Candle;

/// QMV `0..8` Smart Money Structural Cycle Nodes (`Sơ đồ 9 Nút Chu Kỳ Làm Giá QMV`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmvCycleNode {
    #[default]
    Node0Accumulation,
    Node1BreakoutStageD,
    /// `Hộp 2`: Nền tái tích lũy trên đường lên (trên `MA50` dốc lên, chưa qua phân phối đỉnh).
    Node2Reaccum,
    Node3MarkupAcceleration,
    Node4BuyingClimax,
    Node5DistributionBox,
    Node6Breakdown,
    /// `Hộp 7`: Nền đi ngang hồi kỹ thuật / tái phân phối SAU KHI đã gãy nền `Node6` (cấm nhầm với `Hộp 2`!).
    Node7Redistrib,
    Node8MarkdownPanic,
}

impl QmvCycleNode {
    #[inline]
    #[must_use]
    pub const fn index(self) -> u8 {
        match self {
            Self::Node0Accumulation => 0,
            Self::Node1BreakoutStageD => 1,
            Self::Node2Reaccum => 2,
            Self::Node3MarkupAcceleration => 3,
            Self::Node4BuyingClimax => 4,
            Self::Node5DistributionBox => 5,
            Self::Node6Breakdown => 6,
            Self::Node7Redistrib => 7,
            Self::Node8MarkdownPanic => 8,
        }
    }

    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::Node0Accumulation => "Nút 0 · Gom Hàng Nền Đáy (Tích Lũy)",
            Self::Node1BreakoutStageD => "Nút 1 · Bứt Phá Khỏi Nền (SOS Pha D)",
            Self::Node2Reaccum => "Nút 2 · Hộp Tái Tích Lũy Trên Đường Lên",
            Self::Node3MarkupAcceleration => "Nút 3 · Đẩy Giá Thân Sóng Chính",
            Self::Node4BuyingClimax => "Nút 4 · Cao Trào Hưng Phấn Nước Rút",
            Self::Node5DistributionBox => "Nút 5 · Hộp Phân Phối Đỉnh Dao Động Lỏng",
            Self::Node6Breakdown => "Nút 6 · Gãy Nền Phân Phối (SOW)",
            Self::Node7Redistrib => "Nút 7 · Hộp Tái Phân Phối Sau Gãy (Bẫy Bắt Đáy!)",
            Self::Node8MarkdownPanic => "Nút 8 · Đè Giá Hoảng Loạn (Markdown)",
        }
    }
}

/// Three crowd sentiment phases across the cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmvSentimentPhase {
    #[default]
    DespairApathy,
    SkepticismOptimism,
    EuphoriaComplacency,
}

/// Five `Cáo – Thỏ` behavioral phases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmvFoxRabbitPhase {
    #[default]
    FoxStealthAccum,
    FoxMarkupLead,
    RabbitFomoChase,
    FoxSilentExit,
    RabbitCapitulation,
}

/// Per-bar output of `QMV_SMART_MONEY_CYCLE`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvCycleBarPoint {
    pub bar_index: usize,
    pub timestamp: i64,
    pub node: QmvCycleNode,
    pub node_number: u8,
    pub sentiment: QmvSentimentPhase,
    pub fox_rabbit: QmvFoxRabbitPhase,
    pub post_breakdown_memory: bool,
    pub weekly_ema200_proxy: Option<f64>,
    pub dist_to_weekly_ema200_pct: Option<f64>,
}

/// Evaluates `QMV_SMART_MONEY_CYCLE` causally in $O(N)$ linear time (`v3.3` with `U2b` High-Tight-Flag enabled).
#[must_use]
pub fn compute_qmv_smart_money_cycle(candles: &[Candle]) -> Vec<QmvCycleBarPoint> {
    compute_qmv_smart_money_cycle_with_htf(candles, true)
}

/// Evaluates `QMV_SMART_MONEY_CYCLE` causally in $O(N)$ linear time, allowing ablation/baseline runs
/// (`enable_htf_reaccum = false`) to reproduce exact pre-`U2b` `v3.2.1` `CAND_C` anchors without contamination.
#[must_use]
pub fn compute_qmv_smart_money_cycle_with_htf(
    candles: &[Candle],
    enable_htf_reaccum: bool,
) -> Vec<QmvCycleBarPoint> {
    let n = candles.len();
    if n == 0 {
        return Vec::new();
    }

    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let sma20 = compute_sma_slices(&closes, 20);
    let sma50 = compute_sma_slices(&closes, 50);
    let ema200 = compute_ema_slices(&closes, 200);
    // Causal proxy for Weekly EMA200 on Daily charts (`EMA(600)` when `n >= 600`, else `EMA(200)`)
    let ema_macro = compute_ema_slices(&closes, 600);
    let atr14 = compute_atr(candles, 14);

    let mut out = Vec::with_capacity(n);
    let mut post_breakdown_memory = false;

    for t in 0..n {
        let c = &candles[t];
        let ma20 = sma20[t].unwrap_or(c.close);
        let ma50 = sma50[t].unwrap_or(c.close);
        let prev_ma20 = t.checked_sub(3).and_then(|i| sma20[i]).unwrap_or(ma20);
        let prev_ma50 = t.checked_sub(5).and_then(|i| sma50[i]).unwrap_or(ma50);
        let ma20_rising = ma20 > prev_ma20 * 1.003;
        let ma50_rising = ma50 > prev_ma50 * 1.002;
        let ma50_falling = ma50 < prev_ma50 * 0.998;
        let ma50_falling_sharply = ma50 < prev_ma50 * 0.990;
        let atr = atr14[t].unwrap_or_else(|| (c.high - c.low).max(c.close.abs() * 0.015));

        let w_start = t.saturating_sub(30);
        let mut hi30 = f64::NEG_INFINITY;
        let mut lo30 = f64::INFINITY;
        for prev_bar in candles.iter().take(t.max(1)).skip(w_start) {
            hi30 = hi30.max(prev_bar.high);
            lo30 = lo30.min(prev_bar.low);
        }
        let mut hi20 = f64::NEG_INFINITY;
        for prev_bar in candles.iter().take(t.max(1)).skip(t.saturating_sub(20)) {
            hi20 = hi20.max(prev_bar.high);
        }
        let mut hi12 = f64::NEG_INFINITY;
        let mut lo12 = f64::INFINITY;
        for bar_k in &candles[t.saturating_sub(11)..=t] {
            hi12 = hi12.max(bar_k.high);
            lo12 = lo12.min(bar_k.low);
        }
        let range12 = (hi12 - lo12).max(1.0e-9);
        let is_tight_flag12 = t >= 25
            && lo12.is_finite()
            && lo12 > 0.0
            && range12 <= 3.0 * atr
            && (range12 / lo12) <= 0.095;
        let mut hi90 = f64::NEG_INFINITY;
        let mut lo150 = f64::INFINITY;
        for bar_k in &candles[t.saturating_sub(150)..=t] {
            lo150 = lo150.min(bar_k.low);
        }
        for bar_k in &candles[t.saturating_sub(90)..=t] {
            hi90 = hi90.max(bar_k.high);
        }
        let had_prior_major_runup = lo150.is_finite() && lo150 > 0.0 && hi90 >= lo150 * 1.38;
        let range30 = (hi30 - lo30).max(1.0e-9);
        let is_sideways_box = t >= 20 && range30 <= 4.8 * atr;
        let is_loose_top_box = range30 >= 3.4 * atr;
        let ext_above_ma50 = if ma50 > 0.0 {
            (c.close - ma50) / ma50
        } else {
            0.0
        };
        let blowoff_climax_bar = ext_above_ma50 >= 0.25
            && (c.high - c.low) >= 2.2 * atr
            && c.close <= c.open + 0.45 * (c.high - c.low);

        // Conflict #1 Fix: Clear `post_breakdown_memory` either on full 30d macro reclaim OR on a
        // confirmed Stage-D higher-low base breakout (`Close > SMA50` 2 bars, `SMA20 >= SMA50` rising,
        // `lo12 > lo30 * 1.04`, `Close > hi20`, and `SMA50` no longer plunging), while keeping V-shaped
        // dead-cat bounces under a plunging `SMA50` (`DIG 03/2022`) locked in `Node7Redistrib`!
        let stage_d_higher_low_reclaim = t >= 30
            && c.close > ma50 * 1.015
            && candles[t - 1].close > ma50
            && ma20 >= ma50 * 0.995
            && ma20_rising
            && !ma50_falling_sharply
            && lo12 > lo30 * 1.04
            && c.close > hi20;

        if t >= 30 && c.close < lo30 && c.close < ma50 && ext_above_ma50 <= -0.03 {
            post_breakdown_memory = true;
        } else if (c.close > ma50 * 1.04 && ma50_rising && c.close >= hi30)
            || stage_d_higher_low_reclaim
        {
            post_breakdown_memory = false;
        }

        let is_htf_reaccum = enable_htf_reaccum
            && !post_breakdown_memory
            && is_tight_flag12
            && c.close >= ma20 * 0.985
            && ma20 >= ma50
            && ma50_rising
            && (0.0..0.32).contains(&ext_above_ma50);

        let node = if t < 25 {
            QmvCycleNode::Node0Accumulation
        } else if ext_above_ma50 >= 0.34 || blowoff_climax_bar {
            QmvCycleNode::Node4BuyingClimax
        } else if !post_breakdown_memory
            && (c.close > hi30 || c.close > hi20)
            && (ma50_rising || ma20_rising)
            && ext_above_ma50 <= 0.14
        {
            QmvCycleNode::Node1BreakoutStageD
        } else if is_htf_reaccum {
            QmvCycleNode::Node2Reaccum
        } else if is_sideways_box {
            if post_breakdown_memory && (c.close <= ma50 * 1.02 || ma50_falling) {
                QmvCycleNode::Node7Redistrib
            } else if c.close >= ma50 * 0.99
                && !ma50_falling
                && ((ext_above_ma50 < 0.16 && (!had_prior_major_runup || !is_loose_top_box))
                    || (enable_htf_reaccum
                        && c.close >= ma20 * 0.985
                        && ma20 >= ma50
                        && ma50_rising
                        && ext_above_ma50 < 0.32
                        && !is_loose_top_box))
            {
                QmvCycleNode::Node2Reaccum
            } else if had_prior_major_runup
                && is_loose_top_box
                && (ext_above_ma50 >= 0.08 || (!ma50_rising && c.close >= ma50 * 0.97))
            {
                QmvCycleNode::Node5DistributionBox
            } else {
                QmvCycleNode::Node0Accumulation
            }
        } else if c.close > ma20 && ma20 >= ma50 && ma50_rising {
            QmvCycleNode::Node3MarkupAcceleration
        } else if c.close < lo30 && c.close < ma50 && !ma50_rising {
            QmvCycleNode::Node6Breakdown
        } else if c.close < ma20 && ma20 < ma50 && ext_above_ma50 <= -0.10 {
            QmvCycleNode::Node8MarkdownPanic
        } else if post_breakdown_memory {
            QmvCycleNode::Node7Redistrib
        } else {
            QmvCycleNode::Node0Accumulation
        };

        let (sentiment, fox_rabbit) = match node {
            QmvCycleNode::Node0Accumulation => (
                QmvSentimentPhase::DespairApathy,
                QmvFoxRabbitPhase::FoxStealthAccum,
            ),
            QmvCycleNode::Node1BreakoutStageD
            | QmvCycleNode::Node2Reaccum
            | QmvCycleNode::Node3MarkupAcceleration => (
                QmvSentimentPhase::SkepticismOptimism,
                QmvFoxRabbitPhase::FoxMarkupLead,
            ),
            QmvCycleNode::Node4BuyingClimax => (
                QmvSentimentPhase::EuphoriaComplacency,
                QmvFoxRabbitPhase::RabbitFomoChase,
            ),
            QmvCycleNode::Node5DistributionBox
            | QmvCycleNode::Node6Breakdown
            | QmvCycleNode::Node7Redistrib => (
                QmvSentimentPhase::EuphoriaComplacency,
                QmvFoxRabbitPhase::FoxSilentExit,
            ),
            QmvCycleNode::Node8MarkdownPanic => (
                QmvSentimentPhase::DespairApathy,
                QmvFoxRabbitPhase::RabbitCapitulation,
            ),
        };

        let macro_ema = ema_macro[t].or(ema200[t]);
        let dist_pct = macro_ema
            .filter(|m| *m > 0.0)
            .map(|m| ((c.close - m) / m) * 100.0);

        out.push(QmvCycleBarPoint {
            bar_index: t,
            timestamp: c.timestamp,
            node,
            node_number: node.index(),
            sentiment,
            fox_rabbit,
            post_breakdown_memory,
            weekly_ema200_proxy: macro_ema,
            dist_to_weekly_ema200_pct: dist_pct,
        });
    }

    out
}
