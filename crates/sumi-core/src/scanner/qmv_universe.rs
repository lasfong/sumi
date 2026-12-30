//! Static & Point-in-Time QMV Universe Taxonomy (`3 Sector Groups × 11 Sectors × DT1/DT2/DT3 × QMV30/60`).
//!
//! Synchronized from Yumeko's QMV V7 reference tables (`division_current`, `qmv60_membership`,
//! and `KNOWLEDGE_MANIFEST.json`) plus dynamic causal `PriceTier` / `LiquidityTier` classifiers.
//! Pure `no_std`-style `const` lookup (`wasm32-unknown-unknown` compatible, zero heap allocation).

use serde::{Deserialize, Serialize};

/// QMV Macro-Cycle Sector Group (`3 Nhóm ngành chu kỳ QMV`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QmvSectorGroup {
    /// Nhóm ngành 1: Nhạy lãi suất & Đòn bẩy tài chính (Ngân hàng, Chứng khoán, BĐS, XD & Thép).
    Group1FinancialLeverage,
    /// Nhóm ngành 2: Đòn bẩy hoạt động & Chu kỳ KQKD (Bán lẻ, Công nghệ, KCN/Cảng, Dầu khí/Hóa chất, F&B...).
    Group2OperatingCycle,
    /// Nhóm ngành 3: Phòng thủ & Bão hòa (Điện, Nước, Bảo hiểm, Dược/Y tế).
    Group3Defensive,
    /// Chỉ số thị trường & Phái sinh.
    MarketIndex,
}

impl QmvSectorGroup {
    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Group1FinancialLeverage => "GROUP_1",
            Self::Group2OperatingCycle => "GROUP_2",
            Self::Group3Defensive => "GROUP_3",
            Self::MarketIndex => "INDEX",
        }
    }

    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::Group1FinancialLeverage => "Nhóm ngành 1 (Tài chính & Đòn bẩy)",
            Self::Group2OperatingCycle => "Nhóm ngành 2 (Chu kỳ & Tăng trưởng)",
            Self::Group3Defensive => "Nhóm ngành 3 (Phòng thủ & Tiện ích)",
            Self::MarketIndex => "Chỉ số & Phái sinh",
        }
    }

    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "1" | "GROUP_1" | "GROUP1" | "NHOM_1" => Some(Self::Group1FinancialLeverage),
            "2" | "GROUP_2" | "GROUP2" | "NHOM_2" => Some(Self::Group2OperatingCycle),
            "3" | "GROUP_3" | "GROUP3" | "NHOM_3" => Some(Self::Group3Defensive),
            "INDEX" => Some(Self::MarketIndex),
            _ => None,
        }
    }
}

/// Canonical QMV Vietnam Equity Sector (`10+1` ngành trọng điểm phục vụ QMV Screener & Backtest Giai đoạn 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QmvSector {
    Banking,
    Brokerage,
    RealEstate,
    ConstructionSteel,
    Retail,
    TechnologyTelecom,
    IndustrialLogistics,
    OilGasChemicals,
    ConsumerFnb,
    UtilitiesDefensive,
    OtherCyclical,
    MarketIndex,
}

impl QmvSector {
    pub const ALL_EQUITY: [Self; 11] = [
        Self::Banking,
        Self::Brokerage,
        Self::RealEstate,
        Self::ConstructionSteel,
        Self::Retail,
        Self::TechnologyTelecom,
        Self::IndustrialLogistics,
        Self::OilGasChemicals,
        Self::ConsumerFnb,
        Self::UtilitiesDefensive,
        Self::OtherCyclical,
    ];

    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Banking => "BANKING",
            Self::Brokerage => "BROKERAGE",
            Self::RealEstate => "REAL_ESTATE",
            Self::ConstructionSteel => "CONSTRUCTION_STEEL",
            Self::Retail => "RETAIL",
            Self::TechnologyTelecom => "TECH_TELECOM",
            Self::IndustrialLogistics => "INDUSTRIAL_LOGISTICS",
            Self::OilGasChemicals => "OIL_GAS_CHEM",
            Self::ConsumerFnb => "CONSUMER_FNB",
            Self::UtilitiesDefensive => "UTILITIES_DEFENSIVE",
            Self::OtherCyclical => "OTHER_CYCLICAL",
            Self::MarketIndex => "INDEX",
        }
    }

    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::Banking => "Ngân hàng",
            Self::Brokerage => "Chứng khoán",
            Self::RealEstate => "BĐS Dân cư",
            Self::ConstructionSteel => "XD & VLXD / Thép",
            Self::Retail => "Bán lẻ",
            Self::TechnologyTelecom => "Công nghệ & Viễn thông",
            Self::IndustrialLogistics => "KCN & Cảng / Logistics",
            Self::OilGasChemicals => "Dầu khí & Hóa chất",
            Self::ConsumerFnb => "Thực phẩm & Thủy sản (F&B)",
            Self::UtilitiesDefensive => "Điện, Nước, Bảo hiểm & Dược",
            Self::OtherCyclical => "Công nghiệp, Dệt may & Khác",
            Self::MarketIndex => "Chỉ số & Phái sinh",
        }
    }

    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "BANKING" | "BANK" => Some(Self::Banking),
            "BROKERAGE" | "SECURITIES" => Some(Self::Brokerage),
            "REAL_ESTATE" | "REALESTATE" | "BDS" => Some(Self::RealEstate),
            "CONSTRUCTION_STEEL" | "STEEL" | "CONSTRUCTION" => Some(Self::ConstructionSteel),
            "RETAIL" => Some(Self::Retail),
            "TECH_TELECOM" | "TECH" => Some(Self::TechnologyTelecom),
            "INDUSTRIAL_LOGISTICS" | "KCN" | "LOGISTICS" => Some(Self::IndustrialLogistics),
            "OIL_GAS_CHEM" | "OIL_GAS" | "CHEMICALS" => Some(Self::OilGasChemicals),
            "CONSUMER_FNB" | "FNB" => Some(Self::ConsumerFnb),
            "UTILITIES_DEFENSIVE" | "UTILITIES" | "DEFENSIVE" => Some(Self::UtilitiesDefensive),
            "OTHER_CYCLICAL" | "OTHER" => Some(Self::OtherCyclical),
            "INDEX" => Some(Self::MarketIndex),
            _ => None,
        }
    }
}

/// QMV Institutional Money-Flow Tier (`DT1 / DT2 / DT3` — Ma trận 9 Quả Bóng DM01).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QmvMoneyTier {
    /// DT1: Cổ phiếu Tạo lập / Large-cap dẫn dắt chất lượng cao.
    Dt1,
    /// DT2: Mid-cap tăng trưởng / lan tỏa thân sóng.
    Dt2,
    /// DT3: Small-cap / Đầu cơ / Trà đá cuối sóng (cấm bắt đáy theo `qmv-kt01-bot-010`).
    Dt3,
    /// Chỉ số hoặc mã ngoài phân lớp cơ sở.
    IndexOrOther,
}

impl QmvMoneyTier {
    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Dt1 => "DT1",
            Self::Dt2 => "DT2",
            Self::Dt3 => "DT3",
            Self::IndexOrOther => "OTHER",
        }
    }

    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::Dt1 => "DT1 (Tạo lập / Dẫn dắt)",
            Self::Dt2 => "DT2 (Mid-cap Lan tỏa)",
            Self::Dt3 => "DT3 (Small-cap / Đầu cơ)",
            Self::IndexOrOther => "Chỉ số / Khác",
        }
    }

    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "DT1" => Some(Self::Dt1),
            "DT2" => Some(Self::Dt2),
            "DT3" => Some(Self::Dt3),
            "OTHER" | "INDEX" => Some(Self::IndexOrOther),
            _ => None,
        }
    }
}

/// Causal Point-in-Time QMV V7 Price Tier (`Phân loại Thị giá: Trà đá <10k, 10–30k, 30–50k, ≥50k`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QmvPriceTier {
    /// Trà đá (`< 10,000 VND`).
    PennyUnder10k,
    /// Thị giá thấp–vừa (`10,000 .. < 30,000 VND`).
    Low10To30k,
    /// Thị giá trung bình (`30,000 .. < 50,000 VND`).
    Mid30To50k,
    /// Thị giá cao (`>= 50,000 VND`).
    High50kPlus,
}

impl QmvPriceTier {
    /// Classifies a close price (auto-normalizing both raw VND `46850.0` and `'000 VND` `46.85`).
    #[inline]
    #[must_use]
    pub fn from_close_price(close: f64) -> Self {
        let vnd = if close > 0.0 && close < 500.0 {
            close * 1_000.0
        } else {
            close
        };
        if vnd < 10_000.0 {
            Self::PennyUnder10k
        } else if vnd < 30_000.0 {
            Self::Low10To30k
        } else if vnd < 50_000.0 {
            Self::Mid30To50k
        } else {
            Self::High50kPlus
        }
    }

    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::PennyUnder10k => "UNDER_10K",
            Self::Low10To30k => "10K_30K",
            Self::Mid30To50k => "30K_50K",
            Self::High50kPlus => "OVER_50K",
        }
    }

    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::PennyUnder10k => "Trà đá (< 10k)",
            Self::Low10To30k => "10k – 30k",
            Self::Mid30To50k => "30k – 50k",
            Self::High50kPlus => "≥ 50k",
        }
    }

    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "UNDER_10K" | "PENNY" | "TRA_DA" => Some(Self::PennyUnder10k),
            "10K_30K" => Some(Self::Low10To30k),
            "30K_50K" => Some(Self::Mid30To50k),
            "OVER_50K" | "50K_PLUS" => Some(Self::High50kPlus),
            _ => None,
        }
    }
}

/// Causal Point-in-Time 20-bar Average Volume Tier (`Ngưỡng thanh khoản QMV V7: ≥50,000 cp/phiên`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QmvLiquidityTier {
    /// `< 10,000` cp/phiên — Thanh khoản cạn kiệt (loại khỏi giải ngân chuẩn QMV).
    IlliquidUnder10k,
    /// `10,000 .. < 50,000` cp/phiên — Thanh khoản nhỏ.
    Small10kTo50k,
    /// `50,000 .. < 1,000,000` cp/phiên — Thanh khoản vừa (đạt chuẩn QMV V7).
    Standard50kTo1M,
    /// `>= 1,000,000` cp/phiên — Thanh khoản lớn.
    High1MPlus,
}

impl QmvLiquidityTier {
    #[inline]
    #[must_use]
    pub fn from_avg_vol_20(avg_vol_20: f64) -> Self {
        if !avg_vol_20.is_finite() || avg_vol_20 < 10_000.0 {
            Self::IlliquidUnder10k
        } else if avg_vol_20 < 50_000.0 {
            Self::Small10kTo50k
        } else if avg_vol_20 < 1_000_000.0 {
            Self::Standard50kTo1M
        } else {
            Self::High1MPlus
        }
    }

    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::IlliquidUnder10k => "UNDER_10K_VOL",
            Self::Small10kTo50k => "10K_50K_VOL",
            Self::Standard50kTo1M => "50K_1M_VOL",
            Self::High1MPlus => "OVER_1M_VOL",
        }
    }
}

/// Static QMV metadata profile for a Vietnam equity symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct QmvSymbolProfile {
    pub symbol: &'static str,
    pub sector_group: QmvSectorGroup,
    pub sector: QmvSector,
    pub money_tier: QmvMoneyTier,
    pub in_qmv30: bool,
    pub in_qmv60: bool,
    pub in_yumeko_core10: bool,
    /// `true` when sourced directly from Yumeko QMV reference tables; `false` when inferred via ICB/ADTV rules.
    pub exact_yumeko_tier: bool,
}

/// Canonical `QMV30` basket (30 pillar stocks across 5 economic groups).
pub const QMV30_SYMBOLS: [&str; 30] = [
    "BID", "BSR", "BVH", "CTG", "DCM", "DGW", "FPT", "GAS", "GEX", "GMD", "HAH", "HCM", "HPG",
    "IDC", "KDH", "MBB", "MWG", "PHR", "PNJ", "POW", "PVS", "SAB", "SSI", "TCB", "VCB", "VCI",
    "VHM", "VIC", "VJC", "VNM",
];

/// Canonical `QMV60` watchlist universe (60 stocks).
pub const QMV60_SYMBOLS: [&str; 60] = [
    "ACB", "BID", "BMP", "BSR", "BVH", "CTG", "CTR", "DCM", "DDV", "DGW", "DPG", "DPM", "DXG",
    "FPT", "GAS", "GEX", "GMD", "GVR", "HAH", "HCM", "HDB", "HHV", "HPG", "IDC", "KBC", "KDH",
    "MBB", "MBS", "MSH", "MSN", "MWG", "NLG", "NT2", "PAN", "PC1", "PHR", "PNJ", "POW", "PVD",
    "PVS", "PVT", "REE", "SAB", "SIP", "SSI", "STB", "TCB", "TCX", "VCB", "VCG", "VCI", "VGC",
    "VHC", "VHM", "VIC", "VJC", "VND", "VNM", "VPB", "VTP",
];

/// Yumeko Core 10 reference portfolio symbols.
pub const YUMEKO_CORE10_SYMBOLS: [&str; 10] = [
    "BID", "FPT", "MBB", "SAB", "SSI", "TCX", "VCB", "VCI", "VNM", "VTP",
];

/// Sumi-covered `DT1` institutional/leader stocks (53 symbols).
pub const QMV_DT1_SUMI_SYMBOLS: [&str; 53] = [
    "ACB", "BID", "BSR", "BVH", "BWE", "CTG", "DCM", "DGC", "DGW", "DHG", "DPM", "FPT", "GAS",
    "GEX", "GMD", "GVR", "HAH", "HCM", "HDB", "HPG", "HVN", "IDC", "KBC", "LPB", "MBB", "MSN",
    "MWG", "NT2", "PLX", "PNJ", "POW", "PVD", "PVS", "PVT", "REE", "SAB", "SHB", "SSB", "SSI",
    "STB", "TCB", "TPB", "VCB", "VCI", "VHM", "VIB", "VIC", "VJC", "VND", "VNM", "VPB", "VRE",
    "VTP",
];

/// Sorted QMV symbol taxonomy table (1036 symbols; binary-searchable in `O(log N)`).
pub static QMV_SYMBOL_PROFILES: [QmvSymbolProfile; 1036] = [
    QmvSymbolProfile {
        symbol: "AAA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "AAH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "AAM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "AAS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "AAT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "AAV",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "ABB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ABC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ABI",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "ABS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "ABW",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ACB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ACM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "ACS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ACV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ADG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ADP",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ADS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "AFX",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "AGE",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "AGF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "AGG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "AGM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "AGR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "AIC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "AIG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ALV",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "AMS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "AMV",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "ANV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "APC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "APF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "APG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "APH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "API",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "APP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "APS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ASG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ASM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ASP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ATA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ATG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "AVG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BAB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BAF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BBT",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BCA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BCC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BCE",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BCG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BCM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BCR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BDT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BFC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BGE",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BHC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BHN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BIC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BID",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: true,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BIG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BII",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BKC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BKG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BLF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BLI",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BMC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BMD",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BMI",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BMJ",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BMK",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BMP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BMS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BNA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BOT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BQB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BRR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BSI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BSL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BSQ",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BSR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BTB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BTH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BTP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BVB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "BVG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BVH",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BVL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BVS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "BWE",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "C47",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "C4G",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "C69",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CAD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CAG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CAP",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CAR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CAT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CBI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CC1",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CCC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CCI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CCL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CCS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CCV",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CDC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CDO",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CEO",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CHP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CHS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CIA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CID",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CIG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CII",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CIP",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CK8",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CKA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CKD",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CKG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CLI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CLL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CMG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CMM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CMV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CMX",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CNC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CNG",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CNT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "COM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CPA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CPC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CPI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CQN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CRC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CRE",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CSC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CSM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CSV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CT6",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CTD",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CTF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CTG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CTI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CTP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "CTR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CTS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CTX",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "CVN",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "D11",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "D2D",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DAD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DAH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DAN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DBC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DBD",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DBM",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DC1",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DC2",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DC4",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DCL",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DCM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DCR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DCS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DCT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DDG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DDM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DDV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DFF",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DGC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DGT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DGW",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DHA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DHB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DHC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DHG",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DHM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DHN",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DHT",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DIC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DIG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DIH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DL1",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DLG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DMC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DMN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DNN",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DNR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DNW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DP1",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DP3",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DPG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DPM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DPR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DRC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DRH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DRI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DRL",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DS3",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DSC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DSE",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DSH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DSN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DSP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DST",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DTA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DTD",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DTG",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DTI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DTK",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DTL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DTP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DTR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DTV",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DVG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DVM",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DVN",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DVP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DWC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DXG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "DXP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "DXS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "EAD",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ECO",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "EIB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "EIC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "EID",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ELC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "EMC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "EME",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "EMS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "EVF",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "EVG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "EVS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "F88",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "FCM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "FCN",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "FCS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "FID",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "FIR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "FIT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "FMC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "FOC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "FOX",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "FPT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: true,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "FRT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "FT1",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "FTM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "FTS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "G20",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "G36",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GAS",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GCF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GDA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GDH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "GDT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GDW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GEE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GEG",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "GEL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "GEX",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GHC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GIL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GKM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "GMD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GMH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GMX",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GND",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GPC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "GSP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GTN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GTX",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "GVR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "GVT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "H11",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HAC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HAD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HAG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HAH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HAM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HAP",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HAR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HAX",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HBC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HBE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HBH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HCC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HCD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HCM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HCS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HD6",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HDA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HDB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HDC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HDG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HEV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HGM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HHG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HHP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HHS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HHV",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HID",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HII",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HIO",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HJC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HJS",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HKB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HKT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HLB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HLD",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HMG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HMR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HMS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HNA",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HNG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HNM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HNXINDEX",
        sector_group: QmvSectorGroup::MarketIndex,
        sector: QmvSector::MarketIndex,
        money_tier: QmvMoneyTier::IndexOrOther,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HOM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HPA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HPG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HPH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HPP",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HPX",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HQC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HRC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HSG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HSL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HSV",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HT1",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HTI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HTL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HTM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HTN",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HTP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HTT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HTV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HU4",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HUT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "HVA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HVH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HVN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HVT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HVX",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "HWS",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "ICN",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ICT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "IDC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "IDI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "IDJ",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "IDV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "IFS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "IJC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "ILS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "IMP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "INN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "IPA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "IRC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ISH",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ITC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ITD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ITQ",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "ITS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "IVS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "JOS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "JVC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KAI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "KBC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KCB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KDC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "KDH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KHD",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "KHG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "KHP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KHS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KLB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "KMR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KOS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "KSB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KSD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KSE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KSQ",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "KST",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KSV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "KTS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "KVC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "L10",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "L14",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "L40",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "L62",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LAI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LAS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LAW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LBC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LBE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LBM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LCC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LCD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LCG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LCM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LCS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LCW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LDG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "LDP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LDW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LG9",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LGC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LGL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LGM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LHC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LHG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LIC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LIG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "LIX",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LKW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LLM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LM7",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LMC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LMH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LMI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LNC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LO5",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LPB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LPS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "LPT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LQN",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LSG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LSS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "LTC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LTG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LUT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "LYF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "M10",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MA1",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MAS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MBB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: true,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MBG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MBN",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MBS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MBT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MC3",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MCC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MCD",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MCF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MCG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MCH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MCI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MCM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "MCO",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MCP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MCT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MDA",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MDC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MDF",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MDG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MEC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MED",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MEF",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MEG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MEL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MES",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MFS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MGC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MGG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MGR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MH3",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MHC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MHL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MHP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MHY",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MIE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MIG",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MIM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MKP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MKV",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MLC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MLS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MML",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MNB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MND",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MPC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MPT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MPY",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MQB",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MQN",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MRF",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MSB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MSH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MSN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MSR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "MST",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MTB",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MTC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MTG",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MTH",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MTL",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MTM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MTP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MTS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MTV",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MTX",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MVB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MVC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MVN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MWG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MXC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "MZG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NAB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NAC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NAF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NAG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "NAP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NAS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NAU",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NAV",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NAW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NBB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NBC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NBE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NBP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NBR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NBT",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NBW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NCG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NCP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NCS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NCT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ND2",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NDC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NDF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NDN",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "NDP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NDT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NDW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NDX",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NED",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "NEM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NET",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NFC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NGC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NHA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "NHC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NHD",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "NHH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NHP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NHT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NHV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NJC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NKG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "NLG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NLS",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NNB",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NNQ",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NNT",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NO1",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NOS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NQB",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NQN",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NQT",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NRC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "NS2",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NSC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NSG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NSH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "NSL",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NSS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NST",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NT2",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NTB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NTC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NTF",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NTH",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NTL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NTP",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NTT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NTW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NUE",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NVB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "NVL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "NVT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NWT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "NXT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "OCB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "OCH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ODE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "OGC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "OIL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ONE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ONW",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "OPC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ORS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PAC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "PAI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PAN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PAP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PAS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PAT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PBP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PBT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PC1",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PCB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "PCC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PCE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PCF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PCG",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PCH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "PCM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PCN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PCT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PDB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PDC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PDN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PDR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PDT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PDV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PEC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PEG",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PEN",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PEQ",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PET",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PFL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PGB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PGC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PGD",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PGI",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PGN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PGS",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PGT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PHC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PHH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PHN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PHP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PHR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PHS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PIA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PIC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PID",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PIS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PIT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PIV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "PJC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PJS",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PJT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PKR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PLA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PLC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PLE",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PLO",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PLP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "PLX",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PMB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PMC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PME",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PMG",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PMJ",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PMP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PMS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PMT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PNC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PND",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PNJ",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PNP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PNT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "POB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "POM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "POS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "POT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "POV",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "POW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PPC",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PPE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PPH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PPI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PPP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PPS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PPT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PPY",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PQN",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PRC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PRE",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PRO",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PRT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PSB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PSC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PSD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "PSE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PSG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PSH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PSI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "PSL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PSN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PSP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PSW",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "PTC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTD",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTE",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTI",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTO",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PTX",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PV2",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVG",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVO",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVV",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVX",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PVY",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PWA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PX1",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PXC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PXI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PXL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PXM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PXS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "PXT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "PYU",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QBR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QBS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QCC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QCG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QHD",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QHW",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QLD",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QLT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QNC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QNP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QNS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "QNT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QNU",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QNW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QPH",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QSP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QST",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QTC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "QTP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "RAL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "RCL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "REE",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "RIC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "RTB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "RYG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "S4A",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "S99",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SAB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: true,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SAF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SAM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SAS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SB1",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SBB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SBG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SBL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SBR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SBS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SBT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SC5",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SCI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SCJ",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SCL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SCR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SCS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SD2",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SD6",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SD9",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SDA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SDD",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SDE",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SEA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SED",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SGB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SGI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SGN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SGP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SGR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SGS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SGT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SHA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SHB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SHC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SHE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SHI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SHN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SHP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SHS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SID",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SIP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SIV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SJD",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SJE",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SJG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SJM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SJS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SKG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SKH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SKN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SMC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SMN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SMT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SNZ",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SPM",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SRA",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SRB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SRF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SRT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SSB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SSI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: true,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "ST8",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "STB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "STC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "STH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "STK",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "STP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SVD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SVN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SZB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SZC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "SZE",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "SZL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TA6",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TA9",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TAL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TAR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TCB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TCD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TCH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TCI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TCL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TCM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TCO",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TCR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TCT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TCX",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: true,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TD6",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TDC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TDG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TDH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TDM",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TDP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TDS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TDW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TED",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TEG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TH1",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::Retail,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "THG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "THN",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "THT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "THU",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TID",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TIE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TIG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TIN",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TIP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TJC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TL4",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TLD",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TLG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TLH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TMB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TMS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TMT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TNC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TNG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TNH",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TNI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TNS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TNT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TNV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TOS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TPB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TPC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TRA",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TRC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TS5",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TSA",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TSC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TSD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TT6",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TTA",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TTC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TTF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TTG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TTH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TTL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TTN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TTP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TTS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TV1",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TV2",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TV3",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TV4",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TVB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TVC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TVD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TVN",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TVS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "TVT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "TYA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "UDC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "UDJ",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "UDL",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "UIC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "UNI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "V68",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VAB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VAF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VBB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VBT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VC2",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VC3",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VC7",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VCB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: true,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VCG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VCI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: true,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VCK",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VCP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VCR",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VCS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VDS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VE1",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VE3",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VE4",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VE8",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VEA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VES",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VET",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VFC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VFG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VFR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VFS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VGC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VGG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VGI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VGL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VGP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VGR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VGS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VGT",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VGV",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VHC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VHE",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VHF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VHG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VHH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VHI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VHL",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VHM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VID",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIM",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIT",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VIW",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VIX",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VJC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VKC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VKD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VKP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VLA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VLB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VLC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VLF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VLG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VLP",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VLS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VMA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VMC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VMD",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VMG",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VMK",
        sector_group: QmvSectorGroup::Group3Defensive,
        sector: QmvSector::UtilitiesDefensive,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VMS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VN30",
        sector_group: QmvSectorGroup::MarketIndex,
        sector: QmvSector::MarketIndex,
        money_tier: QmvMoneyTier::IndexOrOther,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VN30F1!",
        sector_group: QmvSectorGroup::MarketIndex,
        sector: QmvSector::MarketIndex,
        money_tier: QmvMoneyTier::IndexOrOther,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VNA",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VNC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VND",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VNE",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VNG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VNI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VNINDEX",
        sector_group: QmvSectorGroup::MarketIndex,
        sector: QmvSector::MarketIndex,
        money_tier: QmvMoneyTier::IndexOrOther,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VNM",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: true,
        in_qmv60: true,
        in_yumeko_core10: true,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VNXALL",
        sector_group: QmvSectorGroup::MarketIndex,
        sector: QmvSector::MarketIndex,
        money_tier: QmvMoneyTier::IndexOrOther,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VOS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VPB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Banking,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VPG",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VPH",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VPI",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VPL",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VPR",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VPX",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VRE",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::RealEstate,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VSC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VSF",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VSG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VSN",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VST",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VTD",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VTE",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::TechnologyTelecom,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VTG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VTH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VTI",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VTK",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VTO",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VTP",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt1,
        in_qmv30: false,
        in_qmv60: true,
        in_yumeko_core10: true,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VTV",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "VTZ",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OilGasChemicals,
        money_tier: QmvMoneyTier::Dt2,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VVS",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "VXB",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "WSB",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::ConsumerFnb,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "WSS",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::Brokerage,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "WTC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::IndustrialLogistics,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "XHC",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "XMC",
        sector_group: QmvSectorGroup::Group1FinancialLeverage,
        sector: QmvSector::ConstructionSteel,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: false,
    },
    QmvSymbolProfile {
        symbol: "XPH",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
    QmvSymbolProfile {
        symbol: "YEG",
        sector_group: QmvSectorGroup::Group2OperatingCycle,
        sector: QmvSector::OtherCyclical,
        money_tier: QmvMoneyTier::Dt3,
        in_qmv30: false,
        in_qmv60: false,
        in_yumeko_core10: false,
        exact_yumeko_tier: true,
    },
];

/// Strips optional `"EXCHANGE:"` prefix (`"HOSE:FPT" -> "FPT"`) and looks up its [`QmvSymbolProfile`].
#[must_use]
pub fn lookup_qmv_profile(ticker_or_symbol: &str) -> Option<&'static QmvSymbolProfile> {
    let trimmed = ticker_or_symbol.trim();
    let raw_sym = match trimmed.rsplit_once(':') {
        Some((_, s)) => s.trim(),
        None => trimmed,
    };
    if raw_sym.is_empty() {
        return None;
    }
    QMV_SYMBOL_PROFILES
        .binary_search_by(|entry| {
            entry
                .symbol
                .bytes()
                .cmp(raw_sym.bytes().map(|b| b.to_ascii_uppercase()))
        })
        .ok()
        .map(|idx| &QMV_SYMBOL_PROFILES[idx])
}

/// Returns `true` if `exchange` belongs to the Vietnam stock/derivatives market (`HOSE`, `HNX`, `UPCOM`).
#[inline]
#[must_use]
pub fn is_vn_exchange(exchange: &str) -> bool {
    matches!(
        exchange.trim().to_ascii_uppercase().as_str(),
        "HOSE" | "HSX" | "HNX" | "UPCOM"
    )
}

/// Folds any Vietnamese/English string into lowercase ASCII by converting Unicode uppercase to
/// lowercase (`to_lowercase()`), mapping Vietnamese precomposed vowels and `đ/Đ -> d`, and
/// stripping Unicode combining diacritical marks (`U+0300..=U+036F`).
#[must_use]
pub fn fold_vn_ascii_lower(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        for lc in ch.to_lowercase() {
            if ('\u{0300}'..='\u{036f}').contains(&lc) {
                continue;
            }
            let mapped = match lc {
                'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ'
                | 'ấ' | 'ẩ' | 'ẫ' | 'ậ' => 'a',
                'đ' => 'd',
                'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' => {
                    'e'
                }
                'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' => 'i',
                'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ'
                | 'ớ' | 'ở' | 'ỡ' | 'ợ' => 'o',
                'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' => {
                    'u'
                }
                'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' => 'y',
                other => other,
            };
            out.push(mapped);
        }
    }
    out
}

/// Extracts a 2-to-4-digit leading ICB code from strings such as `"8355"`,
/// `"9500 ↳ Cong nghe phan mem"`, or `"ICB 1757"`.
#[must_use]
pub fn extract_icb_digits(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let stripped = s
        .strip_prefix("ICB")
        .or_else(|| s.strip_prefix("icb"))
        .map_or(s, str::trim);
    let digits: String = stripped
        .chars()
        .skip_while(|c| c.is_whitespace() || *c == ':' || *c == '-')
        .take_while(char::is_ascii_digit)
        .take(4)
        .collect();
    (digits.len() >= 2).then_some(digits)
}

/// Maps ICB Level-2 (`8300`, `1700`) and Level-4 (`8355`, `1757`, `1737`) codes and/or Vietnamese
/// ICB labels (`"9500 ↳ Cong nghe phan mem"`, `"1700 ↳ Thep"`, `"1700 ↳ Giay"`, `"Ngân hàng"`)
/// deterministically into QMV's canonical `(QmvSectorGroup, QmvSector)` taxonomy (`Upg-5`).
#[must_use]
pub fn map_icb_to_qmv_sector(
    icb_code: Option<&str>,
    icb_label: Option<&str>,
) -> Option<(QmvSectorGroup, QmvSector)> {
    let digits = icb_code
        .and_then(extract_icb_digits)
        .or_else(|| icb_label.and_then(extract_icb_digits));
    let folded_label = {
        let mut buf = String::new();
        if let Some(c) = icb_code {
            buf.push_str(&fold_vn_ascii_lower(c));
            buf.push(' ');
        }
        if let Some(l) = icb_label {
            buf.push_str(&fold_vn_ascii_lower(l));
        }
        buf
    };
    let lbl = folded_label.trim();

    if let Some(ref code) = digits {
        let supersector = &code[..2];
        let sub3 = (code.len() >= 3).then(|| &code[..3]);
        match supersector {
            "83" => return Some((QmvSectorGroup::Group1FinancialLeverage, QmvSector::Banking)),
            "87" => {
                if lbl.contains("bao hiem") {
                    return Some((
                        QmvSectorGroup::Group3Defensive,
                        QmvSector::UtilitiesDefensive,
                    ));
                }
                return Some((
                    QmvSectorGroup::Group1FinancialLeverage,
                    QmvSector::Brokerage,
                ));
            }
            "85" => {
                return Some((
                    QmvSectorGroup::Group3Defensive,
                    QmvSector::UtilitiesDefensive,
                ));
            }
            "86" => {
                if lbl.contains("khu cong nghiep")
                    || lbl.contains("bds kcn")
                    || lbl.contains("industrial")
                {
                    return Some((
                        QmvSectorGroup::Group2OperatingCycle,
                        QmvSector::IndustrialLogistics,
                    ));
                }
                return Some((
                    QmvSectorGroup::Group1FinancialLeverage,
                    QmvSector::RealEstate,
                ));
            }
            "23" => {
                return Some((
                    QmvSectorGroup::Group1FinancialLeverage,
                    QmvSector::ConstructionSteel,
                ));
            }
            "17" => {
                let is_forestry_paper = matches!(sub3, Some("173"))
                    || lbl.contains("giay")
                    || lbl.contains("trong rung")
                    || lbl.contains("lam san")
                    || lbl.contains("khai thac go");
                if is_forestry_paper {
                    return Some((
                        QmvSectorGroup::Group2OperatingCycle,
                        QmvSector::OtherCyclical,
                    ));
                }
                return Some((
                    QmvSectorGroup::Group1FinancialLeverage,
                    QmvSector::ConstructionSteel,
                ));
            }
            "53" => return Some((QmvSectorGroup::Group2OperatingCycle, QmvSector::Retail)),
            "95" | "65" => {
                return Some((
                    QmvSectorGroup::Group2OperatingCycle,
                    QmvSector::TechnologyTelecom,
                ));
            }
            "27" => {
                return Some((
                    QmvSectorGroup::Group2OperatingCycle,
                    QmvSector::IndustrialLogistics,
                ));
            }
            "05" | "13" => {
                return Some((
                    QmvSectorGroup::Group2OperatingCycle,
                    QmvSector::OilGasChemicals,
                ));
            }
            "35" => {
                return Some((QmvSectorGroup::Group2OperatingCycle, QmvSector::ConsumerFnb));
            }
            "75" | "45" => {
                return Some((
                    QmvSectorGroup::Group3Defensive,
                    QmvSector::UtilitiesDefensive,
                ));
            }
            "33" | "37" | "55" | "57" => {
                return Some((
                    QmvSectorGroup::Group2OperatingCycle,
                    QmvSector::OtherCyclical,
                ));
            }
            _ => {}
        }
    }

    if lbl.is_empty() {
        return None;
    }
    if lbl.contains("ngan hang") || lbl.contains("bank") {
        Some((QmvSectorGroup::Group1FinancialLeverage, QmvSector::Banking))
    } else if lbl.contains("chung khoan")
        || lbl.contains("moi gioi")
        || lbl.contains("quan ly tai san")
    {
        Some((
            QmvSectorGroup::Group1FinancialLeverage,
            QmvSector::Brokerage,
        ))
    } else if lbl.contains("khu cong nghiep")
        || lbl.contains("cang bien")
        || lbl.contains("van tai")
        || lbl.contains("logistics")
        || lbl.contains("buu chinh")
    {
        Some((
            QmvSectorGroup::Group2OperatingCycle,
            QmvSector::IndustrialLogistics,
        ))
    } else if lbl.contains("bat dong san") || lbl.contains("bds") {
        Some((
            QmvSectorGroup::Group1FinancialLeverage,
            QmvSector::RealEstate,
        ))
    } else if lbl.contains("thep")
        || lbl.contains("xay dung")
        || lbl.contains("xay lap")
        || lbl.contains("vat lieu")
        || lbl.contains("xi mang")
        || lbl.contains("khai khoang")
        || lbl.contains("khai thac than")
        || lbl.contains("kim loai")
    {
        Some((
            QmvSectorGroup::Group1FinancialLeverage,
            QmvSector::ConstructionSteel,
        ))
    } else if lbl.contains("ban le") || lbl.contains("ban buon") {
        Some((QmvSectorGroup::Group2OperatingCycle, QmvSector::Retail))
    } else if lbl.contains("cong nghe")
        || lbl.contains("phan mem")
        || lbl.contains("phan cung")
        || lbl.contains("vien thong")
        || lbl.contains("dien toan")
    {
        Some((
            QmvSectorGroup::Group2OperatingCycle,
            QmvSector::TechnologyTelecom,
        ))
    } else if lbl.contains("dau khi")
        || lbl.contains("hoa chat")
        || lbl.contains("phan bon")
        || lbl.contains("nhua")
        || lbl.contains("cao su")
    {
        Some((
            QmvSectorGroup::Group2OperatingCycle,
            QmvSector::OilGasChemicals,
        ))
    } else if lbl.contains("thuc pham")
        || lbl.contains("thuy san")
        || lbl.contains("nong san")
        || lbl.contains("bia")
        || lbl.contains("nuoc giai khat")
        || lbl.contains("mia duong")
    {
        Some((QmvSectorGroup::Group2OperatingCycle, QmvSector::ConsumerFnb))
    } else if lbl.contains("bao hiem")
        || lbl.contains("duoc pham")
        || lbl.contains("y te")
        || lbl.contains("cung cap dien")
        || lbl.contains("nuoc sach")
        || lbl.contains("da tien ich")
        || lbl.contains("phan phoi khi")
    {
        Some((
            QmvSectorGroup::Group3Defensive,
            QmvSector::UtilitiesDefensive,
        ))
    } else if lbl.contains("giay")
        || lbl.contains("lam san")
        || lbl.contains("quan ao")
        || lbl.contains("det may")
        || lbl.contains("da giay")
        || lbl.contains("noi that")
        || lbl.contains("gia dung")
        || lbl.contains("thuoc la")
        || lbl.contains("xuat ban")
        || lbl.contains("truyen thong")
        || lbl.contains("du lich")
        || lbl.contains("khach san")
        || lbl.contains("hang khong")
        || lbl.contains("o to")
    {
        Some((
            QmvSectorGroup::Group2OperatingCycle,
            QmvSector::OtherCyclical,
        ))
    } else {
        None
    }
}

/// Returns `true` when a symbol belongs to Financial Supersectors `ICB 83 / 85 / 87`
/// (Banks, Insurance, Brokerage & Financial Services), which are structurally exempt from
/// non-financial working-capital forensic models (`Beneish M-Score`, `Dechow F-Score`, `Altman Z''`).
#[must_use]
pub fn is_forensic_exempt_financial_icb(
    icb_code: Option<&str>,
    icb_label: Option<&str>,
    sector: Option<QmvSector>,
    ticker_or_symbol: &str,
) -> bool {
    let folded = {
        let mut s = String::new();
        if let Some(c) = icb_code {
            s.push_str(&fold_vn_ascii_lower(c));
            s.push(' ');
        }
        if let Some(l) = icb_label {
            s.push_str(&fold_vn_ascii_lower(l));
        }
        s
    };
    if folded.contains("phi tai chinh") || folded.contains("bat dong san") {
        return false;
    }
    if let Some(digits) = icb_code
        .and_then(extract_icb_digits)
        .or_else(|| icb_label.and_then(extract_icb_digits))
    {
        if &digits[..2] == "86" {
            return false;
        }
        if matches!(&digits[..2], "83" | "85" | "87") {
            return true;
        }
    }
    if folded.contains("ngan hang")
        || folded.contains("bao hiem")
        || folded.contains("chung khoan")
        || folded.contains("tai chinh dac thu")
        || folded.contains("quan ly tai san")
    {
        return true;
    }
    if matches!(sector, Some(QmvSector::Banking | QmvSector::Brokerage)) {
        return true;
    }
    let sym = ticker_or_symbol
        .trim()
        .rsplit_once(':')
        .map_or(ticker_or_symbol.trim(), |(_, s)| s.trim())
        .to_ascii_uppercase();
    if matches!(
        resolve_vn_sector_and_group(&sym).1,
        QmvSector::Banking | QmvSector::Brokerage
    ) {
        return true;
    }
    matches!(
        sym.as_str(),
        "ABI"
            | "AIC"
            | "BHI"
            | "BIC"
            | "BLI"
            | "BMI"
            | "BVH"
            | "MIG"
            | "PGI"
            | "PRE"
            | "PTI"
            | "PVI"
            | "VNR"
            | "SDF"
    )
}

/// Resolves `(QmvSectorGroup, QmvSector)` for any Vietnamese equity symbol, including all `318 + 25`
/// non-`QMV_SYMBOL_PROFILES` active & historical delisted/merged symbols (`2008–2026`), indices,
/// derivatives (`VN30F*`), and domestic ETFs (`E1VFVN30`, `FUE*`).
#[must_use]
pub fn resolve_vn_sector_and_group(ticker_or_symbol: &str) -> (QmvSectorGroup, QmvSector) {
    if let Some(prof) = lookup_qmv_profile(ticker_or_symbol) {
        return (prof.sector_group, prof.sector);
    }
    let trimmed = ticker_or_symbol.trim();
    let raw_sym = match trimmed.rsplit_once(':') {
        Some((_, s)) => s.trim(),
        None => trimmed,
    };
    let upper = raw_sym.to_ascii_uppercase();
    if upper.starts_with("VN30F")
        || upper == "E1VFVN30"
        || upper.starts_with("FUE")
        || upper.starts_with("FUC")
        || upper.starts_with("VFMVF")
    {
        return (QmvSectorGroup::MarketIndex, QmvSector::MarketIndex);
    }
    match upper.as_str() {
        "VNINDEX" | "HNXINDEX" | "UPCOMINDEX" | "VN30" | "HNX30" | "VN100" | "VNXALL" => {
            (QmvSectorGroup::MarketIndex, QmvSector::MarketIndex)
        }
        // Banking & Finance (ICB 83 & Specialty Credit 8775)
        "EIB" | "PVF" | "HBB" | "MHB" | "PNB" | "NVB" | "KLB" | "PGB" | "SGB" | "VAB" | "BVB"
        | "VBB" | "BAB" | "ABB" | "EVF" | "TIN" | "F88" => {
            (QmvSectorGroup::Group1FinancialLeverage, QmvSector::Banking)
        }
        // Brokerage & Investment Services (ICB 87)
        "KLS" | "BVS" | "SHS" | "VIG" | "WSS" | "ORS" | "HPC" | "AVS" | "SME" | "TAS" | "VDS"
        | "CTS" | "BSI" | "FTS" | "SBS" | "IVS" | "TVS" | "ART" | "CSI" | "HBS" | "IBC" | "SDF"
        | "VUA" | "TCX" | "DSE" | "DSC" | "VFS" | "AAS" | "APG" | "APS" | "BMS" | "EVS" | "TCI"
        | "TVB" => (
            QmvSectorGroup::Group1FinancialLeverage,
            QmvSector::Brokerage,
        ),
        // Real Estate (ICB 86 residential & commercial)
        "OGC" | "HAG" | "ITA" | "FLC" | "SJS" | "QCG" | "SCR" | "DLG" | "HQC" | "TDH" | "NTL"
        | "PPI" | "VPH" | "NBB" | "HAR" | "LDG" | "DRH" | "CEO" | "HDG" | "IJC" | "TIG" | "BCI"
        | "CLG" | "CRV" | "EFI" | "EIN" | "FDC" | "HD2" | "HPI" | "KAC" | "KHA" | "KSF" | "LEC"
        | "PXA" | "SDI" | "SDU" | "SSH" | "STL" | "THD" | "TIX" | "TN1" | "VRC" | "VRG" => (
            QmvSectorGroup::Group1FinancialLeverage,
            QmvSector::RealEstate,
        ),
        // Construction, Building Materials, Steel & Mining (ICB 23, 175*, 177*)
        "ROS" | "KSS" | "KTB" | "PTK" | "BAM" | "BGM" | "VIS" | "HSG" | "NKG" | "TLH" | "SMC"
        | "POM" | "CII" | "VCG" | "HBC" | "CTD" | "FCN" | "LCG" | "C47" | "C32" | "KSB" | "HT1"
        | "BCC" | "TTF" | "ACC" | "AMC" | "AMY" | "ASD" | "ATB" | "B82" | "BAX" | "BT6" | "BTN"
        | "BTS" | "C92" | "CEE" | "CLH" | "CLM" | "CMI" | "CMS" | "CST" | "CTA" | "CVT" | "CX8"
        | "CYC" | "DID" | "DNP" | "DPS" | "DTC" | "DXV" | "HAN" | "HAS" | "HLC" | "HMC" | "HPM"
        | "HPS" | "HU1" | "HU3" | "HUB" | "ICG" | "KDM" | "KHB" | "KHL" | "KKC" | "KMT" | "KPF"
        | "KSA" | "KSH" | "KTT" | "L18" | "L43" | "L44" | "L61" | "LM8" | "MIC" | "MTA" | "NNC"
        | "PPG" | "RCC" | "S55" | "S96" | "SCG" | "SD1" | "SD3" | "SD5" | "SDH" | "SDN" | "SDP"
        | "SDT" | "SHG" | "SIC" | "SJC" | "SPI" | "SSM" | "TBX" | "TC6" | "TCS" | "TDN" | "TIS"
        | "TKG" | "TKU" | "TLT" | "TMX" | "TND" | "TS3" | "TTB" | "TXM" | "V11" | "V12" | "V15"
        | "V21" | "VC1" | "VC5" | "VC6" | "VC9" | "VCA" | "VCC" | "VE9" | "VMI" | "VPC" | "VSE"
        | "VSI" | "VTA" | "X18" | "YBM" => (
            QmvSectorGroup::Group1FinancialLeverage,
            QmvSector::ConstructionSteel,
        ),
        // Oil, Gas, Chemicals, Fertilizers & Plastics (ICB 05, 13)
        "PVX" | "PVA" | "PVE" | "PVG" | "PVC" | "PGS" | "PGD" | "PLC" | "LAS" | "BFC" | "DRC"
        | "CSM" | "SRC" | "HAI" | "BRC" | "DAG" | "DGL" | "DTT" | "HSI" | "RDP" | "SBV" | "SFG"
        | "SPC" | "TLP" | "TPP" | "VNP" | "VPS" => (
            QmvSectorGroup::Group2OperatingCycle,
            QmvSector::OilGasChemicals,
        ),
        // Food & Beverage, Seafood, Agriculture & Sugar (ICB 35)
        "HVG" | "AVF" | "HNG" | "GTN" | "TAC" | "KDC" | "SBT" | "BHS" | "NHS" | "LSS" | "MPC"
        | "FMC" | "IDI" | "CMX" | "ACL" | "AAN" | "ABT" | "ANT" | "ATS" | "BBC" | "BCF" | "CAN"
        | "CET" | "DAT" | "EPC" | "FDG" | "HAT" | "HHC" | "ICF" | "ILA" | "KDF" | "KGM" | "LAF"
        | "MSC" | "S33" | "SCD" | "SEC" | "SGC" | "SGO" | "SJ1" | "SJF" | "SLS" | "SMB" | "SPD"
        | "SSC" | "SSN" | "TFC" | "THB" | "THV" | "TS4" | "VCF" | "VDL" | "VNH" | "VOC" | "VTF" => {
            (QmvSectorGroup::Group2OperatingCycle, QmvSector::ConsumerFnb)
        }
        // Industrial Goods, Ports, Shipping, Logistics & Packaging (ICB 27 & Industrial Parks)
        "VSP" | "VOS" | "VIP" | "VST" | "VNA" | "PVT" | "DVP" | "TCL" | "SZL" | "D2D" | "TIP"
        | "ALC" | "AME" | "ARM" | "BBS" | "BPC" | "BXH" | "CAV" | "CCR" | "CDN" | "CJC" | "CTB"
        | "CTT" | "DHP" | "DPC" | "DVV" | "DZM" | "GIC" | "HCT" | "HDO" | "HMH" | "HNE" | "HPB"
        | "HRT" | "HSA" | "ILB" | "INC" | "MAC" | "MNC" | "SDC" | "SDG" | "SFI" | "SFN" | "SMA"
        | "SPA" | "SPP" | "STG" | "SWC" | "TBD" | "THI" | "TOT" | "TRV" | "TSB" | "TTZ" | "VBC"
        | "VCM" | "VEC" | "VEF" | "VNF" | "VNL" | "VNS" | "VNT" | "VPK" | "VSA" | "VSM" | "WCS" => {
            (
                QmvSectorGroup::Group2OperatingCycle,
                QmvSector::IndustrialLogistics,
            )
        }
        // Power, Water, Utilities, Pharma, Healthcare & Insurance (ICB 75, 45, 85)
        "DVD" | "JVC" | "DCL" | "IMP" | "TRA" | "DMC" | "PPC" | "VSH" | "TBC" | "BTP" | "PGV"
        | "BMI" | "PVI" | "BIC" | "BTW" | "CLW" | "CMW" | "DBT" | "DNC" | "DNM" | "DTE" | "EBA"
        | "HND" | "PBC" | "SBA" | "SEB" | "SII" | "SP2" | "TIC" | "TMP" | "TTE" | "VDP" | "VNR"
        | "VPD" => (
            QmvSectorGroup::Group3Defensive,
            QmvSector::UtilitiesDefensive,
        ),
        // Technology & Telecommunications (ICB 95, 65)
        "SAM" | "ELC" | "CMG" | "ITD" | "CKV" | "CMT" | "TLC" | "TST" | "VAT" | "VTC" => (
            QmvSectorGroup::Group2OperatingCycle,
            QmvSector::TechnologyTelecom,
        ),
        // Retail & Wholesale Distribution (ICB 53)
        "MWG" | "FRT" | "PET" | "HAX" | "SVC" | "ABR" | "AMD" | "AST" | "BSC" | "BTT" | "CEN"
        | "CLX" | "DMX" | "GMA" | "HTC" | "KLF" | "PNG" | "SFC" | "SVT" | "THS" | "TMC" | "TNA"
        | "TOP" | "VTJ" => (QmvSectorGroup::Group2OperatingCycle, QmvSector::Retail),
        // Forestry/Paper (173*), Textiles/Household (37*), Media (55*), Travel (57*), Autos (33*) & Other Cyclical
        _ => (
            QmvSectorGroup::Group2OperatingCycle,
            QmvSector::OtherCyclical,
        ),
    }
}

/// Input series bundle for Point-in-Time Quarterly `DT1 / DT2 / DT3` reconstitution.
#[derive(Debug, Clone, Copy)]
pub struct PitUniverseFeedInput<'a> {
    pub symbol: &'a str,
    pub adjusted_candles: &'a [crate::model::Candle],
    pub raw_unadjusted_candles: Option<&'a [crate::model::Candle]>,
}

/// Configuration for Point-in-Time Quarterly `DT1 / DT2 / DT3` Universe Reconstitution.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitQuarterConfig {
    /// Trailing sessions strictly prior to quarter start used to measure `ADTV_60` (`60` sessions).
    pub lookback_sessions: usize,
    /// Minimum active trading sessions inside the trailing 95-day window (`20` sessions).
    pub min_active_sessions: usize,
    /// Hard nominal board price floor in raw VND (`10_000.0` VND; `< 10k` is strictly `DT3`).
    pub min_nominal_price_vnd: f64,
    /// Minimum 60-session average daily volume in shares (`10_000.0`).
    pub min_avg_volume_shares: f64,
    /// Top `N` liquid non-penny institutional leaders assigned to `DT1` (`30`).
    pub dt1_top_n: usize,
    /// Upper rank inclusive assigned to `DT2` (`80`, i.e., ranks `31..=80`).
    pub dt2_max_rank: usize,
}

impl Default for PitQuarterConfig {
    fn default() -> Self {
        Self {
            lookback_sessions: 60,
            min_active_sessions: 20,
            min_nominal_price_vnd: 10_000.0,
            min_avg_volume_shares: 10_000.0,
            dt1_top_n: 30,
            dt2_max_rank: 80,
        }
    }
}

/// Point-in-Time classification record for a single symbol at the start of a calendar quarter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitSymbolTierEntry {
    pub symbol: String,
    pub sector_group: QmvSectorGroup,
    pub sector: QmvSector,
    pub money_tier: QmvMoneyTier,
    pub liquidity_rank: Option<usize>,
    pub adtv_60_vnd: f64,
    pub avg_vol_60: f64,
    pub raw_close_vnd: f64,
    pub is_bo_cung: bool,
}

/// Complete Point-in-Time `DT1 / DT2 / DT3` snapshot reconstituted at the start of a calendar quarter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitQuarterlyTierSnapshot {
    pub year: i32,
    pub quarter: u8,
    pub quarter_label: String,
    /// Exact quarter-start boundary in Unix seconds (`00:00:00 UTC` on Jan 1 / Apr 1 / Jul 1 / Oct 1).
    pub effective_from_ts: i64,
    pub active_symbol_count: usize,
    pub dt1_symbols: Vec<String>,
    pub dt2_symbols: Vec<String>,
    pub dt3_count: usize,
    /// Sorted by `symbol` ascending for `O(log N)` binary search.
    pub entries: Vec<PitSymbolTierEntry>,
}

impl PitQuarterlyTierSnapshot {
    /// Looks up a symbol's Point-in-Time entry in `O(log N)` time.
    #[must_use]
    pub fn lookup(&self, ticker_or_symbol: &str) -> Option<&PitSymbolTierEntry> {
        let trimmed = ticker_or_symbol.trim();
        let sym = match trimmed.rsplit_once(':') {
            Some((_, s)) => s.trim(),
            None => trimmed,
        };
        if sym.is_empty() {
            return None;
        }
        self.entries
            .binary_search_by(|e| {
                e.symbol
                    .bytes()
                    .cmp(sym.bytes().map(|b| b.to_ascii_uppercase()))
            })
            .ok()
            .map(|idx| &self.entries[idx])
    }
}

/// Chronologically indexed Point-in-Time Quarterly `DT1 / DT2 / DT3` Universe Table (`2009–2026+`).
///
/// Guarantees **zero survivorship bias** and **zero look-ahead leakage**: every quarter `Q` is
/// computed strictly from bars with `timestamp < Q.effective_from_ts`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitQuarterlyUniverseTable {
    pub config: PitQuarterConfig,
    pub snapshots: Vec<PitQuarterlyTierSnapshot>,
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

impl PitQuarterlyUniverseTable {
    /// Reconstitutes `DT1 / DT2 / DT3` at the start of every calendar quarter across the full span of `feeds`.
    #[must_use]
    pub fn build(feeds: &[PitUniverseFeedInput<'_>], config: PitQuarterConfig) -> Self {
        let mut min_ts = i64::MAX;
        let mut max_ts = i64::MIN;
        for f in feeds {
            if let Some(first) = f.adjusted_candles.first() {
                min_ts = min_ts.min(normalize_candle_ts_sec(first.timestamp));
            }
            if let Some(last) = f.adjusted_candles.last() {
                max_ts = max_ts.max(normalize_candle_ts_sec(last.timestamp));
            }
        }
        if min_ts >= max_ts || min_ts == i64::MAX {
            return Self {
                config,
                snapshots: Vec::new(),
            };
        }

        let (start_year, start_month, _) = crate::data::civil_from_days(min_ts.div_euclid(86_400));
        let (end_year, end_month, _) = crate::data::civil_from_days(max_ts.div_euclid(86_400));
        let start_q = ((start_month.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;
        let end_q = ((end_month.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;

        let lookback = config.lookback_sessions.max(5);
        let min_active = config.min_active_sessions.max(1).min(lookback);
        let staleness_window_secs = 95_i64 * 86_400;

        let mut snapshots = Vec::new();
        let mut cur_y = start_year;
        let mut cur_q = start_q;

        while (cur_y, cur_q) <= (end_year, end_q) {
            let q_month = u32::from((cur_q - 1) * 3 + 1);
            let q_start_ts = crate::data::days_from_civil(cur_y, q_month, 1) * 86_400;
            let active_floor_ts = q_start_ts - staleness_window_secs;

            let mut raw_entries: Vec<PitSymbolTierEntry> = Vec::new();

            for feed in feeds {
                let raw_sym = match feed.symbol.trim().rsplit_once(':') {
                    Some((_, s)) => s.trim(),
                    None => feed.symbol.trim(),
                };
                if raw_sym.is_empty() {
                    continue;
                }
                let sym_upper = raw_sym.to_ascii_uppercase();
                let (sector_group, sector) = resolve_vn_sector_and_group(&sym_upper);
                if sector_group == QmvSectorGroup::MarketIndex {
                    continue;
                }

                // Strictly causal cutoff: ONLY bars strictly before `q_start_ts` (`00:00:00 UTC` of quarter day 1)!
                let adj_end = feed
                    .adjusted_candles
                    .partition_point(|c| normalize_candle_ts_sec(c.timestamp) < q_start_ts);
                if adj_end < min_active {
                    continue;
                }
                let adj_prefix = &feed.adjusted_candles[..adj_end];
                let last_adj_ts = normalize_candle_ts_sec(adj_prefix[adj_end - 1].timestamp);
                if last_adj_ts < active_floor_ts {
                    continue;
                }
                let recent_active = adj_prefix
                    .iter()
                    .rev()
                    .take(lookback)
                    .filter(|c| {
                        normalize_candle_ts_sec(c.timestamp) >= active_floor_ts && c.volume > 0.0
                    })
                    .count();
                if recent_active < min_active {
                    continue;
                }

                let win_start = adj_end.saturating_sub(lookback);
                let adj_win = &adj_prefix[win_start..adj_end];

                let raw_prefix = feed.raw_unadjusted_candles.map(|rc| {
                    let rend =
                        rc.partition_point(|c| normalize_candle_ts_sec(c.timestamp) < q_start_ts);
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
                        let idx =
                            rp.partition_point(|r| normalize_candle_ts_sec(r.timestamp) <= b_ts);
                        if idx > 0 {
                            let r_bar = &rp[idx - 1];
                            let r_ts = normalize_candle_ts_sec(r_bar.timestamp);
                            let base_raw = normalize_nominal_vnd(r_bar.close);
                            if r_ts == b_ts {
                                base_raw
                            } else {
                                let a_idx = adj_prefix.partition_point(|a| {
                                    normalize_candle_ts_sec(a.timestamp) <= r_ts
                                });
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
                            let a_idx = adj_prefix
                                .partition_point(|a| normalize_candle_ts_sec(a.timestamp) <= r0_ts);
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
                    continue;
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
                let is_bo_cung = super::detect_bo_cung_manipulation(adj_prefix).is_bo_cung
                    || dormant_pump_shell
                    || pinned_manipulation;

                raw_entries.push(PitSymbolTierEntry {
                    symbol: sym_upper,
                    sector_group,
                    sector,
                    money_tier: QmvMoneyTier::Dt3,
                    liquidity_rank: None,
                    adtv_60_vnd,
                    avg_vol_60,
                    raw_close_vnd: last_raw_close_vnd,
                    is_bo_cung,
                });
            }

            if !raw_entries.is_empty() {
                // Rank eligible institutional/midcap candidates (`raw_close >= 10,000 VND`, non-bo-cung, liquid)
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

                let active_symbol_count = raw_entries.len();
                let dt3_count =
                    active_symbol_count.saturating_sub(dt1_symbols.len() + dt2_symbols.len());
                raw_entries.sort_by(|a, b| a.symbol.cmp(&b.symbol));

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

        Self { config, snapshots }
    }

    /// Returns the most recent Point-in-Time quarterly snapshot effective at `timestamp` (`effective_from_ts <= ts`).
    #[must_use]
    pub fn snapshot_at(&self, timestamp: i64) -> Option<&PitQuarterlyTierSnapshot> {
        if self.snapshots.is_empty() {
            return None;
        }
        let ts_sec = normalize_candle_ts_sec(timestamp);
        let idx = self
            .snapshots
            .partition_point(|s| s.effective_from_ts <= ts_sec);
        if idx > 0 {
            Some(&self.snapshots[idx - 1])
        } else {
            self.snapshots.first()
        }
    }

    /// Looks up a symbol's exact Point-in-Time entry at `timestamp`.
    #[must_use]
    pub fn entry_at(&self, ticker_or_symbol: &str, timestamp: i64) -> Option<&PitSymbolTierEntry> {
        self.snapshot_at(timestamp)?.lookup(ticker_or_symbol)
    }

    /// Resolves a symbol's Point-in-Time `QmvMoneyTier` at `timestamp`, defaulting unlisted/penny tickers to `Dt3`.
    #[must_use]
    pub fn tier_at(&self, ticker_or_symbol: &str, timestamp: i64) -> QmvMoneyTier {
        self.entry_at(ticker_or_symbol, timestamp)
            .map_or(QmvMoneyTier::Dt3, |e| e.money_tier)
    }
}

/// Resolves dynamic Point-in-Time `DT1 / DT2 / DT3` money tiers + `U4` Top-40 `ADTV_20` 15-session
/// intra-quarter `DT3 -> DT2` promotion strictly causally at `cutoff_timestamp` (`Chặng 3B`),
/// matching `AutonomousTraderSim` (`CAND_K`) 1:1 across Live Screener, Breadth/RRG, Scorecard & Agent.
///
/// Returns `symbol_upper -> (effective_money_tier, is_u4_promoted_dt2)`.
#[must_use]
pub fn resolve_live_pit_dt1_dt2_tiers(
    feeds: &[PitUniverseFeedInput<'_>],
    cutoff_timestamp: Option<i64>,
) -> std::collections::HashMap<String, (QmvMoneyTier, bool)> {
    if feeds.is_empty() {
        return std::collections::HashMap::new();
    }
    let pit_table = PitQuarterlyUniverseTable::build(feeds, PitQuarterConfig::default());
    resolve_live_pit_dt1_dt2_tiers_with_table(&pit_table, feeds, cutoff_timestamp)
}

/// Evaluates [`resolve_live_pit_dt1_dt2_tiers`] reusing a prebuilt [`PitQuarterlyUniverseTable`]
/// across multi-checkpoint walk-forward loops (`[P1-PERF-04]`).
#[must_use]
pub fn resolve_live_pit_dt1_dt2_tiers_with_table(
    pit_table: &PitQuarterlyUniverseTable,
    feeds: &[PitUniverseFeedInput<'_>],
    cutoff_timestamp: Option<i64>,
) -> std::collections::HashMap<String, (QmvMoneyTier, bool)> {
    let mut out = std::collections::HashMap::with_capacity(feeds.len());
    if feeds.is_empty() {
        return out;
    }

    let mut max_ts = 0_i64;
    for f in feeds {
        let sl = match cutoff_timestamp {
            Some(cut) => {
                let k = f
                    .adjusted_candles
                    .partition_point(|b| normalize_candle_ts_sec(b.timestamp) <= cut);
                &f.adjusted_candles[..k]
            }
            None => f.adjusted_candles,
        };
        if let Some(last) = sl.last() {
            max_ts = max_ts.max(normalize_candle_ts_sec(last.timestamp));
        }
    }
    if max_ts <= 0 {
        return out;
    }

    let snap = pit_table.snapshot_at(max_ts);

    // Collect the last 16 common trading timestamps (`<= max_ts`) to evaluate U4 15-session Top-40 ADTV_20 streak.
    let mut session_ts_set = std::collections::BTreeSet::new();
    for f in feeds {
        let sl = match cutoff_timestamp {
            Some(cut) => {
                let k = f
                    .adjusted_candles
                    .partition_point(|b| normalize_candle_ts_sec(b.timestamp) <= cut);
                &f.adjusted_candles[..k]
            }
            None => f.adjusted_candles,
        };
        for b in sl.iter().rev().take(18) {
            session_ts_set.insert(normalize_candle_ts_sec(b.timestamp));
        }
    }
    let recent_sessions: Vec<i64> = session_ts_set
        .into_iter()
        .rev()
        .take(15)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();

    struct SymEval<'a> {
        sym_up: String,
        adj_slice: &'a [crate::model::Candle],
        raw_last_vnd: f64,
        base_tier: QmvMoneyTier,
        pit_bo_cung: bool,
    }

    let mut evals = Vec::with_capacity(feeds.len());
    for f in feeds {
        let sym_up = f
            .symbol
            .trim()
            .rsplit_once(':')
            .map_or(f.symbol.trim(), |(_, s)| s.trim())
            .to_ascii_uppercase();
        let (sg, _) = resolve_vn_sector_and_group(&sym_up);
        if sg == QmvSectorGroup::MarketIndex {
            continue;
        }
        let adj_slice = match cutoff_timestamp {
            Some(cut) => {
                let k = f
                    .adjusted_candles
                    .partition_point(|b| normalize_candle_ts_sec(b.timestamp) <= cut);
                &f.adjusted_candles[..k]
            }
            None => f.adjusted_candles,
        };
        if adj_slice.is_empty() {
            continue;
        }
        let raw_last_vnd = f
            .raw_unadjusted_candles
            .and_then(|rc| {
                let k = match cutoff_timestamp {
                    Some(cut) => {
                        rc.partition_point(|b| normalize_candle_ts_sec(b.timestamp) <= cut)
                    }
                    None => rc.len(),
                };
                if k > 0 {
                    Some(normalize_nominal_vnd(rc[k - 1].close))
                } else {
                    None
                }
            })
            .unwrap_or_else(|| normalize_nominal_vnd(adj_slice.last().unwrap().close));

        let pit_entry = snap.and_then(|s| s.lookup(&sym_up));
        let mut base_tier = pit_entry.map_or(QmvMoneyTier::Dt3, |e| e.money_tier);
        if raw_last_vnd > 0.0 && raw_last_vnd < 10_000.0 {
            base_tier = QmvMoneyTier::Dt3;
        }
        let pit_bo_cung = pit_entry.is_some_and(|e| e.is_bo_cung);
        evals.push(SymEval {
            sym_up,
            adj_slice,
            raw_last_vnd,
            base_tier,
            pit_bo_cung,
        });
    }

    // Evaluate U4 15-session Top-40 ADTV_20 intra-quarter promotion when >= 20 symbols exist
    let mut streak = vec![0usize; evals.len()];
    if evals.len() >= 20 && recent_sessions.len() >= 15 {
        let mut day_adtvs = Vec::with_capacity(evals.len());
        for &sess_ts in &recent_sessions {
            day_adtvs.clear();
            let mut per_sym_adtv = vec![(0.0_f64, 0.0_f64, 0.0_f64); evals.len()];
            for (idx, ev) in evals.iter().enumerate() {
                let pos = ev
                    .adj_slice
                    .partition_point(|b| normalize_candle_ts_sec(b.timestamp) <= sess_ts);
                if pos < 25 {
                    continue;
                }
                let bi = pos - 1;
                if normalize_candle_ts_sec(ev.adj_slice[bi].timestamp) != sess_ts {
                    continue;
                }
                let last_adj = ev.adj_slice.last().unwrap().close.max(1e-6);
                let est_raw_px = ev.raw_last_vnd * (ev.adj_slice[bi].close / last_adj);
                let win20 = &ev.adj_slice[bi.saturating_sub(19)..=bi];
                let adtv20: f64 = win20
                    .iter()
                    .map(|b| (ev.raw_last_vnd * (b.close / last_adj)) * b.volume.max(0.0))
                    .sum::<f64>()
                    / (win20.len() as f64);
                let win25 = &ev.adj_slice[bi.saturating_sub(24)..=bi];
                let v_mean = win25.iter().map(|b| b.volume.max(0.0)).sum::<f64>() / 25.0;
                let v_cv = if v_mean > 1.0 {
                    let var = win25
                        .iter()
                        .map(|b| {
                            let d = b.volume.max(0.0) - v_mean;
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
            for (idx, ev) in evals.iter().enumerate() {
                let (adtv20, est_raw_px, v_cv) = per_sym_adtv[idx];
                if !ev.pit_bo_cung
                    && v_cv > 0.22
                    && est_raw_px >= 15_000.0
                    && adtv20 >= top40_cutoff
                {
                    streak[idx] += 1;
                } else {
                    streak[idx] = 0;
                }
            }
        }
    }

    for (idx, ev) in evals.into_iter().enumerate() {
        let promoted = ev.base_tier == QmvMoneyTier::Dt3 && streak[idx] >= 15;
        let eff_tier = if promoted {
            QmvMoneyTier::Dt2
        } else {
            ev.base_tier
        };
        out.insert(ev.sym_up, (eff_tier, promoted));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_profiles_are_strictly_sorted_for_binary_search() {
        for pair in QMV_SYMBOL_PROFILES.windows(2) {
            assert!(
                pair[0].symbol < pair[1].symbol,
                "QMV_SYMBOL_PROFILES out of order: {} >= {}",
                pair[0].symbol,
                pair[1].symbol
            );
        }
    }

    #[test]
    fn lookup_resolves_prefixed_and_bare_tickers_and_baskets() {
        let fpt = lookup_qmv_profile("HOSE:FPT").expect("FPT profile");
        assert_eq!(fpt.sector, QmvSector::TechnologyTelecom);
        assert_eq!(fpt.money_tier, QmvMoneyTier::Dt1);
        assert!(fpt.in_qmv30 && fpt.in_qmv60 && fpt.in_yumeko_core10);

        let hpg = lookup_qmv_profile("hpg").expect("HPG profile");
        assert_eq!(hpg.sector, QmvSector::ConstructionSteel);
        assert_eq!(hpg.money_tier, QmvMoneyTier::Dt1);
        assert!(hpg.in_qmv30);

        assert_eq!(QMV30_SYMBOLS.len(), 30);
        assert_eq!(QMV60_SYMBOLS.len(), 60);
        assert_eq!(YUMEKO_CORE10_SYMBOLS.len(), 10);
        for sym in QMV60_SYMBOLS {
            assert!(lookup_qmv_profile(sym).expect(sym).in_qmv60);
        }
    }

    #[test]
    fn price_and_liquidity_tiers_classify_vnd_and_thousand_vnd() {
        assert_eq!(
            QmvPriceTier::from_close_price(8_500.0),
            QmvPriceTier::PennyUnder10k
        );
        assert_eq!(
            QmvPriceTier::from_close_price(8.5),
            QmvPriceTier::PennyUnder10k
        );
        assert_eq!(
            QmvPriceTier::from_close_price(24_500.0),
            QmvPriceTier::Low10To30k
        );
        assert_eq!(
            QmvPriceTier::from_close_price(62_000.0),
            QmvPriceTier::High50kPlus
        );
        assert_eq!(
            QmvLiquidityTier::from_avg_vol_20(8_000.0),
            QmvLiquidityTier::IlliquidUnder10k
        );
        assert_eq!(
            QmvLiquidityTier::from_avg_vol_20(120_000.0),
            QmvLiquidityTier::Standard50kTo1M
        );
        assert_eq!(
            QmvLiquidityTier::from_avg_vol_20(2_500_000.0),
            QmvLiquidityTier::High1MPlus
        );
    }

    #[test]
    fn pit_quarterly_universe_enforces_no_lookahead_penny_gate_and_delisting_exit() {
        let mk_series = |start_ymd: (i32, u32, u32),
                         days: usize,
                         adj_px: f64,
                         raw_px: f64,
                         vol: f64|
         -> (Vec<crate::model::Candle>, Vec<crate::model::Candle>) {
            let base_d = crate::data::days_from_civil(start_ymd.0, start_ymd.1, start_ymd.2);
            let mut adj = Vec::with_capacity(days);
            let mut raw = Vec::with_capacity(days);
            let mut d = base_d;
            for i in 0..days {
                while crate::data::weekday_from_days(d) >= 5 {
                    d += 1;
                }
                let ts = d * 86_400;
                let jit = 1.0 + ((i % 7) as f64 - 3.0) * 0.008;
                let v_jit = vol * (0.75 + ((i % 5) as f64) * 0.15);
                adj.push(crate::model::Candle {
                    timestamp: ts,
                    date_label: crate::data::format_utc_date(ts),
                    open: adj_px * jit * 0.995,
                    high: adj_px * jit * 1.01,
                    low: adj_px * jit * 0.99,
                    close: adj_px * jit,
                    volume: v_jit,
                });
                raw.push(crate::model::Candle {
                    timestamp: ts,
                    date_label: crate::data::format_utc_date(ts),
                    open: raw_px * jit * 0.995,
                    high: raw_px * jit * 1.01,
                    low: raw_px * jit * 0.99,
                    close: raw_px * jit,
                    volume: v_jit,
                });
                d += 1;
            }
            (adj, raw)
        };

        // 1. HPG: split-adjusted 1,800 VND in 2010, but nominal raw board price = 38,000 VND (>= 10k) -> MUST be DT1!
        let (hpg_adj, hpg_raw) = mk_series((2009, 9, 1), 320, 1_800.0, 38_000.0, 2_500_000.0);
        // 2. DVD (Delisted after Q3/2010): active in 2009..May 2010, then delisted -> in 2010-Q1 & Q2 DT1/DT2, absent by 2010-Q4!
        let (dvd_adj, dvd_raw) = mk_series((2009, 9, 1), 170, 22_000.0, 22_000.0, 1_500_000.0);
        // 3. PENNY (ITA): massive volume (8M shares) so huge turnover, MUST still be locked to DT3 because raw_close = 7,500 < 10,000 VND!
        let (ita_adj, ita_raw) = mk_series((2009, 9, 1), 320, 7_500.0, 7_500.0, 8_000_000.0);
        // 4. VHM (Future IPO in July 2010): MUST NOT appear in 2010-Q1 or 2010-Q2 (zero look-ahead)!
        let (vhm_adj, vhm_raw) = mk_series((2010, 7, 5), 140, 85_000.0, 85_000.0, 3_000_000.0);

        let feeds = [
            PitUniverseFeedInput {
                symbol: "HOSE:HPG",
                adjusted_candles: &hpg_adj,
                raw_unadjusted_candles: Some(&hpg_raw),
            },
            PitUniverseFeedInput {
                symbol: "HOSE:DVD",
                adjusted_candles: &dvd_adj,
                raw_unadjusted_candles: Some(&dvd_raw),
            },
            PitUniverseFeedInput {
                symbol: "HOSE:ITA",
                adjusted_candles: &ita_adj,
                raw_unadjusted_candles: Some(&ita_raw),
            },
            PitUniverseFeedInput {
                symbol: "HOSE:VHM",
                adjusted_candles: &vhm_adj,
                raw_unadjusted_candles: Some(&vhm_raw),
            },
        ];

        let cfg = PitQuarterConfig {
            lookback_sessions: 60,
            min_active_sessions: 20,
            min_nominal_price_vnd: 10_000.0,
            min_avg_volume_shares: 10_000.0,
            dt1_top_n: 2,
            dt2_max_rank: 3,
        };
        let table = PitQuarterlyUniverseTable::build(&feeds, cfg);

        let ts_2010_q1 = crate::data::days_from_civil(2010, 1, 15) * 86_400;
        assert_eq!(table.tier_at("HPG", ts_2010_q1), QmvMoneyTier::Dt1);
        assert_eq!(table.tier_at("DVD", ts_2010_q1), QmvMoneyTier::Dt1);
        assert_eq!(
            table.tier_at("ITA", ts_2010_q1),
            QmvMoneyTier::Dt3,
            "Nominal < 10,000 VND stock must be forced to DT3 despite huge turnover"
        );
        assert!(
            table.entry_at("VHM", ts_2010_q1).is_none(),
            "Future IPO VHM must not leak into 2010-Q1"
        );

        let ts_2010_q4 = crate::data::days_from_civil(2010, 10, 15) * 86_400;
        assert!(
            table.entry_at("DVD", ts_2010_q4).is_none(),
            "Delisted DVD must naturally exit PIT universe by 2010-Q4"
        );
        assert_eq!(table.tier_at("VHM", ts_2010_q4), QmvMoneyTier::Dt1);
    }

    #[test]
    fn pit_quarterly_universe_handles_pre_quarter_stock_split_crossing_10k_and_missing_raw_bars() {
        // Stock A (`SPL`): trades at 18,000 VND nominal (adj = 9,000) in Q1, then executes a 2:1 stock
        // split right before 2015-Q3 (`2015-06-29`), dropping nominal board price to 9,200 VND (< 10,000 VND)!
        // Stock B (`GAP`): trades at 24,000 VND nominal (adj = 4,000), with missing early raw bars -> must
        // reconstruct 24,000 VND nominal via ratio scaling instead of falling back to split-adjusted 4,000 VND!
        let mut spl_adj = Vec::new();
        let mut spl_raw = Vec::new();
        let mut gap_adj = Vec::new();
        let mut gap_raw = Vec::new();
        let base_d = crate::data::days_from_civil(2015, 1, 5);
        let split_d = crate::data::days_from_civil(2015, 6, 29);
        let mut d = base_d;
        for i in 0..140_usize {
            while crate::data::weekday_from_days(d) >= 5 {
                d += 1;
            }
            let ts = d * 86_400;
            let jit = 1.0 + ((i % 5) as f64 - 2.0) * 0.006;
            let vol = 1_200_000.0 * (0.8 + (i % 4) as f64 * 0.15);
            spl_adj.push(crate::model::Candle {
                timestamp: ts,
                date_label: crate::data::format_utc_date(ts),
                open: 9_100.0 * jit,
                high: 9_300.0 * jit,
                low: 9_000.0 * jit,
                close: 9_200.0 * jit,
                volume: vol,
            });
            let spl_nom = if d >= split_d { 9_200.0 } else { 18_400.0 };
            spl_raw.push(crate::model::Candle {
                timestamp: ts,
                date_label: crate::data::format_utc_date(ts),
                open: spl_nom * 0.99,
                high: spl_nom * 1.01,
                low: spl_nom * 0.98,
                close: spl_nom,
                volume: vol,
            });

            gap_adj.push(crate::model::Candle {
                timestamp: ts,
                date_label: crate::data::format_utc_date(ts),
                open: 3_950.0 * jit,
                high: 4_080.0 * jit,
                low: 3_920.0 * jit,
                close: 4_000.0 * jit,
                volume: vol,
            });
            if (45..=95).contains(&i) {
                gap_raw.push(crate::model::Candle {
                    timestamp: ts,
                    date_label: crate::data::format_utc_date(ts),
                    open: 23_800.0 * jit,
                    high: 24_400.0 * jit,
                    low: 23_600.0 * jit,
                    close: 24_000.0 * jit,
                    volume: vol,
                });
            }
            d += 1;
        }

        let feeds = [
            PitUniverseFeedInput {
                symbol: "HOSE:SPL",
                adjusted_candles: &spl_adj,
                raw_unadjusted_candles: Some(&spl_raw),
            },
            PitUniverseFeedInput {
                symbol: "HOSE:GAP",
                adjusted_candles: &gap_adj,
                raw_unadjusted_candles: Some(&gap_raw),
            },
        ];
        let cfg = PitQuarterConfig {
            lookback_sessions: 50,
            min_active_sessions: 20,
            min_nominal_price_vnd: 10_000.0,
            min_avg_volume_shares: 10_000.0,
            dt1_top_n: 2,
            dt2_max_rank: 3,
        };
        let table = PitQuarterlyUniverseTable::build(&feeds, cfg);

        // Before split (2015-Q2, effective 2015-04-01): SPL nominal is 18,400 VND >= 10k -> DT1;
        // GAP reconstructs ~24,000 VND nominal despite missing early/late raw bars -> DT1!
        let ts_q2 = crate::data::days_from_civil(2015, 4, 10) * 86_400;
        assert_eq!(table.tier_at("SPL", ts_q2), QmvMoneyTier::Dt1);
        assert_eq!(table.tier_at("GAP", ts_q2), QmvMoneyTier::Dt1);

        // After 2:1 split right before 2015-Q3 (`2015-06-29` -> 9,200 VND < 10k): SPL is strictly demoted to DT3!
        let ts_q3 = crate::data::days_from_civil(2015, 7, 10) * 86_400;
        assert_eq!(
            table.tier_at("SPL", ts_q3),
            QmvMoneyTier::Dt3,
            "Post-split nominal < 10,000 VND stock before quarter boundary must demote to DT3"
        );
        assert_eq!(table.tier_at("GAP", ts_q3), QmvMoneyTier::Dt1);
    }

    #[test]
    fn map_icb_to_qmv_sector_handles_l2_l4_codes_and_vietnamese_unicode_labels() {
        assert_eq!(
            map_icb_to_qmv_sector(Some("8355"), Some("Ngân hàng")),
            Some((QmvSectorGroup::Group1FinancialLeverage, QmvSector::Banking))
        );
        assert_eq!(
            map_icb_to_qmv_sector(None, Some("9500 ↳ Cong nghe phan mem")),
            Some((
                QmvSectorGroup::Group2OperatingCycle,
                QmvSector::TechnologyTelecom
            ))
        );
        assert_eq!(
            map_icb_to_qmv_sector(None, Some("1700 ↳ Thep")),
            Some((
                QmvSectorGroup::Group1FinancialLeverage,
                QmvSector::ConstructionSteel
            ))
        );
        assert_eq!(
            map_icb_to_qmv_sector(Some("1757"), None),
            Some((
                QmvSectorGroup::Group1FinancialLeverage,
                QmvSector::ConstructionSteel
            ))
        );
        assert_eq!(
            map_icb_to_qmv_sector(Some("1737"), Some("Giấy")),
            Some((
                QmvSectorGroup::Group2OperatingCycle,
                QmvSector::OtherCyclical
            ))
        );
        assert_eq!(
            map_icb_to_qmv_sector(None, Some("1700 ↳ Giay")),
            Some((
                QmvSectorGroup::Group2OperatingCycle,
                QmvSector::OtherCyclical
            ))
        );
        assert_eq!(
            map_icb_to_qmv_sector(Some("8600"), Some("Bất động sản Khu công nghiệp")),
            Some((
                QmvSectorGroup::Group2OperatingCycle,
                QmvSector::IndustrialLogistics
            ))
        );
        assert_eq!(
            map_icb_to_qmv_sector(
                None,
                Some("8600 ↳ Cac cong ty Dau co va phat trien bat Dong san")
            ),
            Some((
                QmvSectorGroup::Group1FinancialLeverage,
                QmvSector::RealEstate
            ))
        );
        assert!(is_forensic_exempt_financial_icb(
            Some("8355"),
            None,
            None,
            "ACB"
        ));
        assert!(is_forensic_exempt_financial_icb(
            None,
            Some("8500 ↳ Bao hiem nhan tho"),
            None,
            "BVH"
        ));
        assert!(is_forensic_exempt_financial_icb(
            Some("8777"),
            None,
            None,
            "SSI"
        ));
        assert!(!is_forensic_exempt_financial_icb(
            Some("9500"),
            Some("Công nghệ phần mềm"),
            Some(QmvSector::TechnologyTelecom),
            "FPT"
        ));
        // Non-QMV_SYMBOL_PROFILES coverage & ETF exclusion
        assert_eq!(
            resolve_vn_sector_and_group("HOSE:ACC"),
            (
                QmvSectorGroup::Group1FinancialLeverage,
                QmvSector::ConstructionSteel
            )
        );
        assert_eq!(
            resolve_vn_sector_and_group("HNX:ART"),
            (
                QmvSectorGroup::Group1FinancialLeverage,
                QmvSector::Brokerage
            )
        );
        assert_eq!(
            resolve_vn_sector_and_group("HOSE:E1VFVN30"),
            (QmvSectorGroup::MarketIndex, QmvSector::MarketIndex)
        );
        assert_eq!(
            resolve_vn_sector_and_group("HOSE:FUEVFVND"),
            (QmvSectorGroup::MarketIndex, QmvSector::MarketIndex)
        );
    }
}
