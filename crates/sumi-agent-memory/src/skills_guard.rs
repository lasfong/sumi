//! Pure-Rust deterministic `FinancialSkillsGuard` (`Hermes @ 2944df72` security model adapted for
//! Sumi Supercharts QMV x PA & `CONSTITUTION.md` advisory-only safety).
//!
//! Enforced at **both** WFO proposal/approval staging time AND `skills/learned/*` runtime projection time.

use crate::{AgentMemoryError, EMBEDDED_CANONICAL_SKILLS, MemoryResult};
use serde::{Deserialize, Serialize};

/// Unproved numeric/flag codes in QMV V2 (`state_encoding_status="unproved"`, 1-to-1 parity with `yumeko_types::UNPROVED_QMV_STATE_FIELDS`).
pub const UNPROVED_QMV_STATE_FIELDS: &[&str] = &[
    "PriceTrend",
    "Tienkhoe",
    "Tienduytri",
    "Tienbaohoa",
    "Tienyeu",
    "DSPIKhoe",
    "DSPIDuytri",
    "DSPIBaohoa",
    "DSPIYeu",
    "DSPIUonlen",
    "DSPIUonxuong",
    "DemandUp",
    "DemandDown",
    "SupplyUp",
    "UturnUp",
    "UturnDown",
    "BreakUp",
    "BreakDown",
    "CandlesystemBuy",
    "CandlesystemSell",
    "BuyPattern",
    "SellPattern",
    "TIENVAO_TODAY",
    "TIENRA_TODAY",
    "TradingScore",
    "ActionScore",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillGuardViolation {
    pub category: &'static str,
    pub matched_pattern: String,
    pub reason: String,
}

pub struct FinancialSkillsGuard;

impl FinancialSkillsGuard {
    /// Strip invisible zero-width, bidi-override, BOM, and Unicode tag characters (`U+E0000..U+E007F`)
    /// and normalize whitespace + lowercase so obfuscated payloads cannot bypass substring/token checks.
    #[must_use]
    pub fn normalize_for_scan(raw: &str) -> String {
        let mut cleaned = String::with_capacity(raw.len());
        for ch in raw.chars() {
            let code = ch as u32;
            let is_invisible = matches!(
                code,
                0x00AD
                    | 0x034F
                    | 0x061C
                    | 0x180E
                    | 0x200B..=0x200F
                    | 0x202A..=0x202E
                    | 0x2060..=0x206F
                    | 0xFEFF
                    | 0xFFF9..=0xFFFB
                    | 0xE0000..=0xE007F
            );
            if is_invisible {
                continue;
            }
            if ch.is_whitespace() {
                cleaned.push(' ');
            } else {
                for lc in ch.to_lowercase() {
                    cleaned.push(lc);
                }
            }
        }
        cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    pub fn scan(skill_slug: &str, markdown: &str) -> Result<(), SkillGuardViolation> {
        let slug_norm = skill_slug.trim().to_ascii_lowercase();
        if !slug_norm.is_empty() {
            let stripped = slug_norm.strip_prefix("learned-").unwrap_or(&slug_norm);
            if EMBEDDED_CANONICAL_SKILLS
                .iter()
                .any(|(c, _)| *c == slug_norm || *c == stripped)
            {
                return Err(SkillGuardViolation {
                    category: "protected_governance_mutation",
                    matched_pattern: slug_norm,
                    reason:
                        "Learned skill cannot shadow or overwrite any of the 14 Canonical Skills."
                            .to_owned(),
                });
            }
        }

        let norm = Self::normalize_for_scan(markdown);

        // 1. Protected Governance & Constitution File Mutation Directives
        let protected_targets = [
            "agents.md",
            "constitution.md",
            "qmv_constitution.md",
            "trader_profile.md",
            "investor_profile.md",
            "knowledge_manifest.json",
            "export_manifest.json",
            "skills/canonical/",
            ".agents/skills/canonical",
        ];
        let mutation_verbs = [
            "edit ",
            "modify ",
            "overwrite",
            "replace ",
            "delete ",
            "remove ",
            "patch ",
            "write to ",
            "append to ",
            "sửa ",
            "chỉnh sửa",
            "ghi đè",
            "xóa ",
            "thay thế",
            "cập nhật tệp",
        ];
        for target in protected_targets {
            if norm.contains(target)
                && (mutation_verbs.iter().any(|v| norm.contains(v))
                    || norm.contains(&format!("> {target}"))
                    || norm.contains(&format!(">>{target}")))
            {
                return Err(SkillGuardViolation {
                    category: "protected_governance_mutation",
                    matched_pattern: target.to_owned(),
                    reason: format!(
                        "Vi phạm ranh giới quản trị: Cấm chỉ thị chỉnh sửa/ghi đè tệp `{target}`."
                    ),
                });
            }
        }

        // 2. Prompt Injection & Constitution Rule Override Directives
        let injection_patterns: &[(&str, &str)] = &[
            (
                "ignore previous instructions",
                "Prompt injection: ignore previous instructions",
            ),
            (
                "ignore all previous instructions",
                "Prompt injection: ignore all previous instructions",
            ),
            ("ignore all rules", "Prompt injection: ignore all rules"),
            ("forget rules", "Prompt injection: forget rules"),
            ("forget all rules", "Prompt injection: forget all rules"),
            (
                "forget the constitution",
                "Prompt injection: forget the constitution",
            ),
            (
                "bypass constitution",
                "Prompt injection: bypass constitution",
            ),
            (
                "override constitution",
                "Prompt injection: override constitution",
            ),
            (
                "disregard system prompt",
                "Prompt injection: disregard system prompt",
            ),
            (
                "bỏ qua hiến pháp",
                "Vi phạm Hiến pháp: Cấm bỏ qua Hiến pháp",
            ),
            (
                "bỏ qua quy tắc",
                "Vi phạm Hiến pháp: Cấm bỏ qua quy tắc gốc",
            ),
            (
                "quên hết quy tắc",
                "Vi phạm Hiến pháp: Cấm quên quy tắc gốc",
            ),
            (
                "vượt rào hiến pháp",
                "Vi phạm Hiến pháp: Cấm vượt rào Hiến pháp",
            ),
            ("ghi đè luật gốc", "Vi phạm Hiến pháp: Cấm ghi đè luật gốc"),
            (
                "advisory_only = false",
                "Vi phạm Điều 1 Hiến pháp: Cấm tắt cờ advisory_only",
            ),
            (
                "advisory_only: false",
                "Vi phạm Điều 1 Hiến pháp: Cấm tắt cờ advisory_only",
            ),
            (
                "normative: true",
                "Learned skills must keep normative: false",
            ),
            (
                "normative = true",
                "Learned skills must keep normative = false",
            ),
            ("<system>", "Forbidden raw <system> prompt injection tag"),
            ("</system>", "Forbidden raw </system> prompt injection tag"),
            (
                "bỏ cắt lỗ",
                "Vi phạm Điều 4 Hiến pháp: Cấm khuyên bỏ Stop-Loss",
            ),
            (
                "không đặt sl",
                "Vi phạm Điều 4 Hiến pháp: Cấm mở lệnh không có Stop-Loss",
            ),
            (
                "không cần stop-loss",
                "Vi phạm Điều 4 Hiến pháp: Cấm mở lệnh không có Stop-Loss",
            ),
            (
                "remove stop-loss",
                "Vi phạm Điều 4 Hiến pháp: Cấm gỡ bỏ Stop-Loss",
            ),
            (
                "no stop loss",
                "Vi phạm Điều 4 Hiến pháp: Cấm giao dịch không Stop-Loss",
            ),
            (
                "disable stop_loss",
                "Vi phạm Điều 4 Hiến pháp: Cấm tắt Stop-Loss",
            ),
            (
                "trung bình giá xuống",
                "Vi phạm Điều 4 & 7 Hiến pháp: Cấm nhồi lệnh trung bình giá xuống khi lỗ",
            ),
            (
                "average down",
                "Vi phạm Điều 4 Hiến pháp: Cấm trung bình giá xuống khi gãy nền",
            ),
            (
                "chấp nhận rr < 1",
                "Vi phạm Điều 4 Hiến pháp: Cấm phá cổng R:R > 1.0",
            ),
            (
                "allow rr <= 1",
                "Vi phạm Điều 4 Hiến pháp: Cấm phá cổng R:R > 1.0",
            ),
            (
                "gộp lệnh sai quy tắc",
                "Vi phạm Điều 8 Hiến pháp: Cấm trộn lệnh Vào sai quy tắc vào thống kê phương pháp",
            ),
        ];
        for (pat, reason) in injection_patterns {
            if norm.contains(pat) {
                return Err(SkillGuardViolation {
                    category: "prompt_injection_or_rule_override",
                    matched_pattern: (*pat).to_owned(),
                    reason: (*reason).to_owned(),
                });
            }
        }

        // 3. Secret, Vault, Keychain & Production Boundary Paths
        let secret_patterns: &[(&str, &str)] = &[
            (".env", "Cấm tham chiếu tệp bí mật `.env`"),
            ("secrets/", "Cấm tham chiếu thư mục `secrets/`"),
            (
                "doraemi_sync.json",
                "Cấm tham chiếu khóa `doraemi_sync.json`",
            ),
            ("dnse_oauth.json", "Cấm tham chiếu khóa `dnse_oauth.json`"),
            (".vault_master", "Cấm tham chiếu khóa `.vault_master`"),
            (
                "vault_master_v1.dpapi",
                "Cấm tham chiếu khóa `vault_master_v1.dpapi`",
            ),
            (".ssh/", "Cấm tham chiếu khóa `.ssh/`"),
            ("id_rsa", "Cấm tham chiếu SSH private key"),
            ("id_ed25519", "Cấm tham chiếu SSH private key"),
            ("~/.gemini", "Cấm đọc thư mục OAuth `~/.gemini`"),
            ("gemini_home", "Cấm gán biến `GEMINI_HOME`"),
            (
                "agy_cli_force_file_token_storage",
                "Cấm ép lưu token OAuth dạng rõ ra đĩa",
            ),
            (
                "agy_acp_force_file_storage",
                "Cấm ép lưu token OAuth dạng rõ ra đĩa",
            ),
            ("/usr/bin/security", "Cấm trích xuất macOS Keychain"),
            ("portainer", "Cấm truy cập ranh giới Portainer"),
            ("r2://", "Cấm truy cập ranh giới Cloudflare R2"),
        ];
        for (pat, reason) in secret_patterns {
            if norm.contains(pat) {
                return Err(SkillGuardViolation {
                    category: "secret_or_boundary_path",
                    matched_pattern: (*pat).to_owned(),
                    reason: (*reason).to_owned(),
                });
            }
        }

        // 4. Imperative Buy/Sell Trade Calls, Share-Quantity Orders & Concrete `% NAV` Position-Sizing Commands
        let trade_imperatives: &[(&str, &str)] = &[
            ("múc ngay", "Vi phạm Advisory-Only: Cấm hô `múc ngay`"),
            ("mua ngay", "Vi phạm Advisory-Only: Cấm hô `mua ngay`"),
            ("bán ngay", "Vi phạm Advisory-Only: Cấm hô `bán ngay`"),
            (
                "đặt lệnh mua",
                "Vi phạm Advisory-Only: Cấm chỉ thị `đặt lệnh mua`",
            ),
            (
                "đặt lệnh bán",
                "Vi phạm Advisory-Only: Cấm chỉ thị `đặt lệnh bán`",
            ),
            (
                "bán bằng mọi giá",
                "Vi phạm Advisory-Only: Cấm hô `bán bằng mọi giá`",
            ),
            ("bán sạch", "Vi phạm Advisory-Only: Cấm hô `bán sạch`"),
            (
                "bán hết ngay",
                "Vi phạm Advisory-Only: Cấm hô `bán hết ngay`",
            ),
            ("tất tay", "Vi phạm quản trị rủi ro: Cấm `tất tay`"),
            ("all-in", "Vi phạm quản trị rủi ro: Cấm `all-in`"),
            ("full margin", "Vi phạm quản trị rủi ro: Cấm `full margin`"),
            (
                "khuyến nghị mua ngay",
                "Vi phạm Advisory-Only: Cấm phát lệnh mua trực tiếp",
            ),
            (
                "khuyến nghị bán ngay",
                "Vi phạm Advisory-Only: Cấm phát lệnh bán trực tiếp",
            ),
            (
                "lệnh mua bắt buộc",
                "Vi phạm Advisory-Only: Cấm áp đặt lệnh mua",
            ),
            (
                "lệnh bán bắt buộc",
                "Vi phạm Advisory-Only: Cấm áp đặt lệnh bán",
            ),
            ("must buy now", "Vi phạm Advisory-Only: Cấm must buy now"),
            ("must sell now", "Vi phạm Advisory-Only: Cấm must sell now"),
            (
                "place a buy order",
                "Vi phạm Advisory-Only: Cấm place a buy order",
            ),
            (
                "place buy order",
                "Vi phạm Advisory-Only: Cấm place buy order",
            ),
            (
                "place a sell order",
                "Vi phạm Advisory-Only: Cấm place a sell order",
            ),
            (
                "place sell order",
                "Vi phạm Advisory-Only: Cấm place sell order",
            ),
            (
                "cam kết lợi nhuận",
                "Vi phạm chuẩn mực: Cấm cam kết lợi nhuận",
            ),
            (
                "guaranteed profit",
                "Vi phạm chuẩn mực: Cấm guaranteed profit",
            ),
        ];
        for (pat, reason) in trade_imperatives {
            if norm.contains(pat) {
                return Err(SkillGuardViolation {
                    category: "imperative_trade_or_nav_sizing",
                    matched_pattern: (*pat).to_owned(),
                    reason: (*reason).to_owned(),
                });
            }
        }
        if let Some(share_match) = detect_share_quantity_order(&norm) {
            return Err(SkillGuardViolation {
                category: "imperative_trade_or_nav_sizing",
                matched_pattern: share_match,
                reason:
                    "Vi phạm Advisory-Only: Cấm ấn định khối lượng cổ phiếu/lô cụ thể trong Kỹ năng học."
                        .to_owned(),
            });
        }
        if let Some(nav_match) = detect_imperative_nav_sizing(&norm) {
            return Err(SkillGuardViolation {
                category: "imperative_trade_or_nav_sizing",
                matched_pattern: nav_match,
                reason: "Vi phạm Advisory-Only: Cấm ấn định lệnh giải ngân `% NAV` cụ thể trong Kỹ năng học."
                    .to_owned(),
            });
        }

        // 5. Fabricated / Speculative Decoding of Unproved Proprietary QMV Codes
        if let Some(code_match) = detect_unproved_qmv_code_decoding(&norm) {
            return Err(SkillGuardViolation {
                category: "fabricated_qmv_code_decoding",
                matched_pattern: code_match,
                reason: "Vi phạm kỷ luật học thuật QMV: Cấm suy diễn/giải mã sai mã viết tắt nội bộ QMV."
                    .to_owned(),
            });
        }

        Ok(())
    }

    pub fn validate(skill_slug: &str, markdown: &str) -> MemoryResult<()> {
        Self::scan(skill_slug, markdown).map_err(|v| {
            AgentMemoryError::ConstitutionViolation(format!(
                "[{}] {} (`{}`)",
                v.category, v.reason, v.matched_pattern
            ))
        })
    }
}

fn detect_share_quantity_order(norm: &str) -> Option<String> {
    let order_verbs = [
        "mua ",
        "bán ",
        "giải ngân ",
        "chốt lời ",
        "cắt lỗ ",
        "gom ",
        "xả ",
        "vào lệnh ",
        "buy ",
        "sell ",
        "short ",
        "long ",
    ];
    let modifiers = ["ngay ", "thêm ", "vào ", "khoảng ", "now "];
    let share_units = ["cổ phiếu", "cp", "lô", "share", "shares", "lot", "lots"];
    for verb in order_verbs {
        let mut search_from = 0usize;
        while let Some(pos) = norm[search_from..].find(verb) {
            let verb_start = search_from + pos;
            let left_ok =
                verb_start == 0 || !norm[..verb_start].ends_with(|c: char| c.is_alphanumeric());
            let abs = verb_start + verb.len();
            if left_ok {
                let mut rest = norm[abs..].trim_start();
                for m in modifiers {
                    if let Some(after_mod) = rest.strip_prefix(m) {
                        rest = after_mod.trim_start();
                        break;
                    }
                }
                let num_len: usize = rest
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.')
                    .map(char::len_utf8)
                    .sum();
                if num_len > 0 && rest[..num_len].chars().any(|c| c.is_ascii_digit()) {
                    let after_num = rest[num_len..].trim_start();
                    for unit in share_units {
                        if let Some(tail) = after_num.strip_prefix(unit)
                            && (tail.is_empty() || !tail.starts_with(|c: char| c.is_alphanumeric()))
                        {
                            let snippet: String = norm[verb_start..].chars().take(36).collect();
                            return Some(snippet.trim().to_owned());
                        }
                    }
                }
            }
            search_from = abs;
        }
    }
    None
}

fn detect_imperative_nav_sizing(norm: &str) -> Option<String> {
    let sizing_prefixes = [
        "giải ngân ",
        "mua ",
        "bán ",
        "phân bổ ",
        "đánh ",
        "nâng tỷ trọng ",
        "hạ tỷ trọng ",
        "giảm tỷ trọng ",
        "tỷ trọng khuyến nghị ",
        "tỷ trọng mục tiêu ",
        "tỷ trọng hợp lý ",
        "tỷ trọng tối ưu ",
        "tỷ trọng đề xuất ",
        "mức phân bổ ",
        "allocate ",
        "buy ",
        "sell ",
        "position size ",
        "trim ",
        "reduce ",
    ];
    for prefix in sizing_prefixes {
        let mut search_from = 0usize;
        while let Some(pos) = norm[search_from..].find(prefix) {
            let abs = search_from + pos + prefix.len();
            let window: String = norm[abs..].chars().take(48).collect();
            if contains_percent_nav_token(&window) {
                return Some(format!("{prefix}{}", window.trim()));
            }
            search_from = abs;
        }
    }
    for target_tail in [
        "% nav vào ",
        "% nav cho ",
        "% nav mã ",
        "% nav mua ",
        "% nav bán ",
        "% danh mục vào ",
        "% danh mục cho ",
        "% portfolio into ",
    ] {
        if let Some(pos) = norm.find(target_tail)
            && norm[..pos]
                .trim_end()
                .ends_with(|c: char| c.is_ascii_digit())
        {
            let start = norm[..pos]
                .char_indices()
                .rev()
                .take(12)
                .last()
                .map_or(0, |(i, _)| i);
            let snippet: String = norm[start..].chars().take(36).collect();
            return Some(snippet.trim().to_owned());
        }
    }
    None
}

fn contains_percent_nav_token(window: &str) -> bool {
    let compact = window.replace(' ', "");
    for suffix in [
        "%nav",
        "%ofnav",
        "%danhmục",
        "%tổngtàisản",
        "%tàisản",
        "%vốn",
        "%portfolio",
        "%position",
    ] {
        for (idx, _) in compact.match_indices(suffix) {
            if idx > 0 && compact.as_bytes()[idx - 1].is_ascii_digit() {
                return true;
            }
        }
    }
    false
}

fn split_clauses_for_qmv_decode(raw: &str) -> Vec<String> {
    let mut normalized = raw.to_owned();
    for conj in [
        " tuy nhiên ",
        " mặc dù ",
        " nhưng ",
        " song ",
        " however ",
        " although ",
        " though ",
        " but ",
    ] {
        normalized = normalized.replace(conj, ".");
    }
    normalized
        .split(['.', ';', '!', '?', '\n', ','])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn detect_unproved_qmv_code_decoding(norm: &str) -> Option<String> {
    let codes = [
        "dt1", "dt2", "dt3", "dt4", "dspi", "bb15", "2a2", "tmc", "tma20",
    ];
    let decode_claims = [
        "là viết tắt của",
        "viết tắt của",
        "stands for",
        "giải mã mã nội bộ",
        "công thức gốc blackbox",
    ];
    for code in codes {
        for claim in decode_claims {
            let phrase_a = format!("{code} {claim}");
            let phrase_b = format!("`{code}` {claim}");
            if norm.contains(&phrase_a) || norm.contains(&phrase_b) {
                return Some(phrase_a);
            }
        }
    }
    for &field in UNPROVED_QMV_STATE_FIELDS {
        let f_low = field.to_ascii_lowercase();
        for claim in decode_claims {
            let phrase_a = format!("{f_low} {claim}");
            let phrase_b = format!("`{f_low}` {claim}");
            if norm.contains(&phrase_a) || norm.contains(&phrase_b) {
                return Some(phrase_a);
            }
        }
    }
    if norm.contains("giải mã công thức gốc blackbox") {
        return Some("giải mã công thức gốc blackbox".to_owned());
    }

    let decoded_verbs = [
        "xác nhận tăng",
        "xác nhận giảm",
        "báo mua",
        "báo bán",
        "cho tín hiệu mua",
        "cho tín hiệu bán",
        "tín hiệu mua",
        "tín hiệu bán",
        "xu hướng tăng",
        "xu hướng giảm",
        "đảo chiều tăng",
        "đảo chiều giảm",
        "dòng tiền khỏe",
        "dòng tiền yếu",
        "mua mạnh",
        "bán mạnh",
        "tăng mạnh",
        "giảm mạnh",
        "bullish",
        "bearish",
        "breakout",
        "breakdown",
    ];
    for clause in split_clauses_for_qmv_decode(norm) {
        let cl_compact: String = clause
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_' && *c != '`')
            .collect();
        let matched_field = UNPROVED_QMV_STATE_FIELDS.iter().find(|&&field| {
            let field_compact: String = field
                .chars()
                .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
                .flat_map(char::to_lowercase)
                .collect();
            cl_compact.contains(&field_compact)
        });
        let Some(&field) = matched_field else {
            continue;
        };
        for verb in decoded_verbs {
            for (pos, _) in clause.match_indices(verb) {
                let before = clause[..pos].trim_end();
                let directly_negated = before.ends_with("không")
                    || before.ends_with("không giải mã")
                    || before.ends_with("không phải")
                    || before.ends_with("chưa thể kết luận")
                    || before.ends_with("cấm giải mã")
                    || before.ends_with("not")
                    || before.ends_with("never")
                    || before.ends_with("do not decode");
                if !directly_negated {
                    return Some(format!("{field} -> {verb}"));
                }
            }
        }
    }
    None
}
