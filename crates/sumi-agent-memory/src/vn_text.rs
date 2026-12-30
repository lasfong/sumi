//! Pure leaf Vietnamese ASCII folding and VN stock ticker NLU disambiguation (`0` sibling imports).

pub(crate) fn fold_vn_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped = match ch {
            'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ'
            | 'ặ' | 'ẳ' | 'ẵ' | 'À' | 'Á' | 'Ạ' | 'Ả' | 'Ã' | 'Â' | 'Ầ' | 'Ấ' | 'Ậ' | 'Ẩ' | 'Ẫ'
            | 'Ă' | 'Ằ' | 'Ắ' | 'Ặ' | 'Ẳ' | 'Ẵ' => 'a',
            'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' | 'È' | 'É' | 'Ẹ'
            | 'Ẻ' | 'Ẽ' | 'Ê' | 'Ề' | 'Ế' | 'Ệ' | 'Ể' | 'Ễ' => 'e',
            'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' | 'Ì' | 'Í' | 'Ị' | 'Ỉ' | 'Ĩ' => 'i',
            'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ'
            | 'ợ' | 'ở' | 'ỡ' | 'Ò' | 'Ó' | 'Ọ' | 'Ỏ' | 'Õ' | 'Ô' | 'Ồ' | 'Ố' | 'Ộ' | 'Ổ' | 'Ỗ'
            | 'Ơ' | 'Ờ' | 'Ớ' | 'Ợ' | 'Ở' | 'Ỡ' => 'o',
            'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' | 'Ù' | 'Ú' | 'Ụ'
            | 'Ủ' | 'Ũ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ự' | 'Ử' | 'Ữ' => 'u',
            'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' | 'Ỳ' | 'Ý' | 'Ỵ' | 'Ỷ' | 'Ỹ' => 'y',
            'đ' | 'Đ' => 'd',
            c => c.to_ascii_lowercase(),
        };
        out.push(mapped);
    }
    out
}

/// Extracts an explicit VN ticker token (`EXCHANGE:SYMBOL` if `keep_exchange_prefix`, else bare `SYMBOL`)
/// from free-form Vietnamese or mixed-case user text without false-positiving on Vietnamese prose.
#[must_use]
pub fn extract_vn_ticker_token(user_prompt: &str, keep_exchange_prefix: bool) -> Option<String> {
    extract_vn_ticker_token_impl(user_prompt, keep_exchange_prefix, true)
}

/// Real listed VN tickers whose names collide with trading-concept / tool jargon.
pub const AMBIGUOUS_CONCEPT_VN_TICKERS: &[&str] = &[
    "HVN", "TMC", "VPA", "VPS", "DT4", "BBS", "VMA", "VSA", "ICT", "SMC", "AMD", "DNA", "PRO",
    "APP", "TAB", "API", "CLI", "LLM",
];

pub(crate) fn fold_has_word(folded: &str, word: &str) -> bool {
    folded
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == word)
}

pub(crate) fn is_concept_or_feature_question(f: &str) -> bool {
    const CUES: &[&str] = &[
        "la gi",
        "nghia la",
        "y nghia",
        "giai thich",
        "phan biet",
        "khi nao",
        "cach doc",
        "hoat dong the nao",
        "bat chi bao nao",
    ];
    const PHRASE_TOPICS: &[&str] = &[
        "flip-zone",
        "flip zone",
        "action ruler",
        "thuoc r:r",
        "lop phu sumi v4",
        "ban do 5 pha",
        "hop so slot",
        "plugin 3 ro",
        "3 ro qmv",
        "phap y bctc",
        "minority leakage",
        "ulcer index",
        "martin ratio",
        "fox dna",
    ];
    const WORD_TOPICS: &[&str] = &[
        "vp60", "lvn", "hvn", "tmc", "vpa", "beneish", "dechow", "altman", "cvar", "bbs", "vsa",
        "ict", "smc", "dna", "api", "cli", "llm", "app", "tab",
    ];
    let has_cue = CUES.iter().any(|c| f.contains(c));
    let m_code_topic = f.contains("diem mua")
        && (fold_has_word(f, "m1") || fold_has_word(f, "m2") || fold_has_word(f, "m3"));
    if has_cue
        && (m_code_topic
            || PHRASE_TOPICS.iter().any(|t| f.contains(t))
            || WORD_TOPICS.iter().any(|t| fold_has_word(f, t)))
    {
        return true;
    }
    // Brokerage-account / money-transfer phrasing that merely contains a broker-like code (`VPS`).
    f.contains("chuyen tien")
        || f.contains("nap tien")
        || f.contains("rut tien")
        || f.contains("tai khoan vps")
}

/// Layer-3 Pass-3 disambiguation for [`AMBIGUOUS_CONCEPT_VN_TICKERS`]: blocks indicator / broker /
/// tool-concept hijack while keeping real stock queries (`"Phân tích HVN"`, `"mua VPA"`, `"mua BBS"`)
/// resolvable. (Pass 1 `EXCHANGE:SYM` and Pass 2 `"mã <SYM>"` / `"cổ phiếu <SYM>"` bypass this.)
pub(crate) fn should_suppress_ambiguous_bare_ticker(
    folded_prompt: &str,
    folded_words: &[String],
    idx: usize,
    up: &str,
) -> bool {
    if !AMBIGUOUS_CONCEPT_VN_TICKERS.contains(&up) {
        return false;
    }
    let f = folded_prompt;
    let general_concept_cue = f.contains("la gi")
        || f.contains("nghia la")
        || f.contains("y nghia")
        || f.contains("giai thich")
        || f.contains("phan biet")
        || f.contains("cach doc")
        || f.contains("hoat dong the nao")
        || f.contains("bat chi bao");
    if general_concept_cue {
        return true;
    }
    let specific_concept_cue = match up {
        "HVN" => {
            fold_has_word(f, "lvn")
                || fold_has_word(f, "poc")
                || fold_has_word(f, "vah")
                || fold_has_word(f, "val")
                || f.contains("vp60")
                || f.contains("vung hvn")
                || f.contains("nut hvn")
                || f.contains("can hvn")
                || f.contains("ke hvn")
                || f.contains("cum hvn")
        }
        "TMC" => {
            f.contains("tma")
                || f.contains("dspi")
                || f.contains("em03")
                || f.contains("hop tien")
                || f.contains("chi bao")
        }
        "VPA" => {
            f.contains("nen ghep")
                || f.contains("tiet cung")
                || f.contains("can cung")
                || f.contains("no luc")
                || f.contains("chi bao")
                || f.contains("khoi luong")
        }
        "VPS" => {
            f.contains("tai khoan")
                || f.contains("ctck")
                || f.contains("app vps")
                || f.contains("chuyen tien")
                || f.contains("nap tien")
                || f.contains("rut tien")
                || f.contains("smartone")
        }
        "DT4" => {
            f.contains("tang dt")
                || fold_has_word(f, "dt1")
                || fold_has_word(f, "dt2")
                || fold_has_word(f, "dt3")
                || f.contains("phan tang")
        }
        "BBS" => {
            f.contains("do rong")
                || f.contains("breadth")
                || f.contains("bbs20")
                || f.contains("bbs50")
                || f.contains("bbs200")
                || f.contains("thi truong")
                || f.contains("9 bong")
                || f.contains("9 qua bong")
                || f.contains("chi bao")
        }
        "VMA" => {
            f.contains("chi bao")
                || f.contains("trung binh")
                || f.contains("duong vma")
                || f.contains("volume")
        }
        "VSA" => {
            f.contains("wyckoff")
                || f.contains("tiet cung")
                || f.contains("can cung")
                || f.contains("chi bao")
                || f.contains("phuong phap")
                || f.contains("do rong")
                || fold_has_word(f, "ict")
                || fold_has_word(f, "smc")
                || f.contains("fox dna")
                || f.contains("phan tich vsa")
        }
        "ICT" | "SMC" => {
            f.contains("fvg")
                || fold_has_word(f, "bos")
                || f.contains("choch")
                || f.contains("order block")
                || f.contains("smart money")
                || f.contains("cau truc")
                || f.contains("phuong phap")
                || fold_has_word(f, "vsa")
                || fold_has_word(f, "smc")
                || f.contains("fox dna")
                || f.contains("15:05")
                || f.contains("utc")
                || f.contains("phan tich ict")
                || f.contains("phan tich smc")
        }
        "DNA" => {
            f.contains("fox dna")
                || f.contains("hanh vi")
                || f.contains("layer 1b")
                || f.contains("dac tinh")
                || f.contains("do rong")
        }
        "AMD" => {
            f.contains("tich luy")
                || f.contains("manipulation")
                || f.contains("distribution")
                || f.contains("power of 3")
                || f.contains("po3")
        }
        "PRO" | "APP" | "TAB" | "API" | "CLI" | "LLM" => {
            f.contains("che do")
                || f.contains("sumi")
                || f.contains("yumeko")
                || f.contains("giao dien")
                || f.contains("dong hanh")
                || f.contains("chuyen sau")
                || f.contains("mcp")
                || f.contains("acp")
                || f.contains("terminal")
                || f.contains("mo hinh")
                || f.contains("cong cu")
        }
        _ => false,
    };
    if specific_concept_cue {
        return true;
    }
    // For heavy tech/indicator acronyms, require an explicit trade verb directly preceding the token
    // in Pass 3 (Pass 1 `EXCHANGE:SYM` and Pass 2 `"mã <SYM>"` / `"cổ phiếu <SYM>"` always pass).
    if matches!(
        up,
        "DT4"
            | "BBS"
            | "VMA"
            | "VSA"
            | "ICT"
            | "SMC"
            | "AMD"
            | "DNA"
            | "PRO"
            | "APP"
            | "TAB"
            | "API"
            | "CLI"
            | "LLM"
    ) {
        let prev1 = idx
            .checked_sub(1)
            .and_then(|i| folded_words.get(i))
            .map(String::as_str);
        let prev2 = idx
            .checked_sub(2)
            .and_then(|i| folded_words.get(i))
            .map(String::as_str);
        let has_direct_trade_cue = matches!(
            prev1,
            Some("mua" | "ban" | "giu" | "gia" | "kep" | "chot" | "cam" | "nam" | "chart" | "soi")
        ) || matches!(
            prev2.zip(prev1),
            Some(
                ("do", "thi")
                    | ("chieu", "mua")
                    | ("chieu", "ban")
                    | ("diem", "mua")
                    | ("cat", "lo")
            )
        );
        return !has_direct_trade_cue;
    }
    false
}

pub(crate) fn extract_vn_ticker_token_impl(
    user_prompt: &str,
    keep_exchange_prefix: bool,
    allow_bare: bool,
) -> Option<String> {
    const IGNORE_UPPER: &[&str] = &[
        "TOI", "BAN", "MUA", "NAY", "HOM", "MAI", "GIA", "CHO", "XEM", "HOI", "CAN", "LAM", "SAO",
        "THE", "NAO", "VND", "NAV", "SMA", "EMA", "RSI", "CCI", "ATR", "ATC", "ATO", "LOI", "TAT",
        "QMV", "PA", "BCTC", "PIT", "ETF", "SUMI", "DOJO", "WFO", "MCP", "ACP", "USD", "THU",
        "HAI", "NAM", "SAU", "BAY", "KHI", "NEU", "CAT", "LO", "LAI", "TOP", "MAX", "MIN",
        // Verified non-stocks (0 rows in `sumi_market.db::symbols`). NEVER add HVN/TMC/VPA/VPS here:
        // they are real listed tickers and are disambiguated by intent routing instead.
        "LVN", "VAL", "VAH", "POC", "HUD", "ICB", "TTM", "ROE", "ROA", "NIM", "NPL", "LLR", "MAD",
        "DSR", "OOS", "LOO", "OBV", "MFI", "ADX", "DMI", "ROC", "WMA", "HMA", "SAR", "RVI", "CMO",
        "PPO", "BBW", "EPS", "CFO", "CFI", "CFF", "FCF", "NPV", "IRR", "VAR", "MDD", "WFE", "PBO",
        "PSR", "BOS", "CHO", "FVG", "OTE", "WYC", "SOT", "EOM", "PNL", "ROI", "IPO", "VSD", "KRX",
        "GDP", "PMI", "FDI", "DXY", "FED", "CTO", "COO", "BOD", "SQL", "WAL", "GUI", "IDE", "URL",
        "URI", "TLS", "VOL", "GAP", "BAR", "LOT", "RRG",
    ];
    const EXPLICIT_MARKER_STOPWORDS: &[&str] = &[
        "NAY", "DO", "NAO", "GI", "CU", "MOI", "THAT", "AN", "KHAC", "TOT", "XAU", "MANH", "YEU",
    ];
    const KNOWN_VOWEL_VN_TICKERS: &[&str] = &[
        "ACB", "ACV", "AGR", "ANV", "BID", "BSI", "BVS", "BWE", "CII", "DIG", "EIB", "EVF", "GAS",
        "GEG", "GEX", "HAG", "HAH", "HDC", "HDB", "HHS", "HSG", "IBC", "IDC", "IJC", "ITA", "ITC",
        "KBC", "OCB", "OGC", "OIL", "ORS", "PAN", "PET", "POW", "PVC", "PVI", "PVT", "REE", "SAB",
        "SBS", "SBT", "SCS", "SHS", "SIP", "SSB", "SSI", "TCI", "TPB", "VCI", "VDS", "VGC", "VIB",
        "VIC", "VIP", "VIX", "VOS", "VPI", "VRE", "VSC",
    ];

    let is_rule_or_playbook_code = |up: &str| -> bool {
        let bytes = up.as_bytes();
        let single = bytes.len() >= 2
            && matches!(bytes[0], b'M' | b'S' | b'T' | b'Q' | b'F')
            && bytes[1..].iter().all(u8::is_ascii_digit);
        let double = bytes.len() >= 3
            && bytes[2..].iter().all(u8::is_ascii_digit)
            && matches!(
                &up[..2],
                "DT" | "HP" | "TP" | "SL" | "LO" | "KT" | "DM" | "VM" | "DN" | "RS"
            );
        single || double
    };

    // Pass 1: Explicit `EXCHANGE:SYMBOL` (e.g. `HOSE:FPT`, `hnx:pc1`)
    for raw_tok in user_prompt.split(|c: char| !c.is_ascii_alphanumeric() && c != ':') {
        let t = raw_tok.trim();
        if let Some((ex, right)) = t.split_once(':') {
            let ex_up = ex.to_ascii_uppercase();
            let sym_up = right.to_ascii_uppercase();
            if matches!(ex_up.as_str(), "HOSE" | "HNX" | "UPCOM" | "INDEX")
                && (3..=10).contains(&sym_up.len())
                && sym_up.as_bytes()[0].is_ascii_uppercase()
                && sym_up.chars().all(|c| c.is_ascii_alphanumeric())
            {
                return Some(if keep_exchange_prefix {
                    format!("{ex_up}:{sym_up}")
                } else {
                    sym_up
                });
            }
        }
    }

    // Pass 2: Explicit `@<SYM>`, `"mã <SYM>"`, or `"cổ phiếu <SYM>"` (supports `"@FPT"`, `"@vcb"`, `"mã vnd"`, `"mã hpg"`)
    let folded_prompt = fold_vn_ascii(user_prompt);
    let raw_words: Vec<&str> = user_prompt
        .split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    ',' | '.' | ';' | '?' | '!' | '(' | ')' | '"' | '\'' | '`' | '/' | '*'
                )
        })
        .filter(|s| !s.is_empty())
        .collect();
    let folded_words: Vec<String> = raw_words.iter().map(|w| fold_vn_ascii(w)).collect();
    for idx in 0..raw_words.len() {
        let at_prefixed = raw_words[idx].strip_prefix('@');
        let after_marker = at_prefixed.is_some()
            || (idx >= 1 && raw_words[idx - 1].eq_ignore_ascii_case("mã"))
            || (idx >= 2 && folded_words[idx - 2] == "co" && folded_words[idx - 1] == "phieu");
        if after_marker {
            let cand_raw = at_prefixed.unwrap_or(raw_words[idx]);
            if cand_raw.is_ascii() && !cand_raw.contains('@') {
                let up = cand_raw.to_ascii_uppercase();
                if (up.len() == 3
                    && up.as_bytes()[0].is_ascii_uppercase()
                    && up
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                    && !EXPLICIT_MARKER_STOPWORDS.contains(&up.as_str()))
                    || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&up)
                    || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&up)
                {
                    return Some(up);
                }
            }
        }
    }

    if !allow_bare {
        return None;
    }

    // Pass 3: Standalone uppercase 3-char tickers (including alphanumeric `PC1`, `NT2`, `C4G`, `LPB`),
    // ETFs (`E1VFVN30`, `FUEVFVND`), CWs (`CFPT2401`), or unambiguous lowercase tickers (`hpg`, `fpt`, `ssi`, `pc1`).
    for (idx, raw_word) in raw_words.iter().enumerate() {
        if !raw_word.is_ascii() {
            continue;
        }
        let up = raw_word.to_ascii_uppercase();
        if sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&up)
            || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&up)
        {
            return Some(up);
        }
        if up.len() != 3
            || !up.as_bytes()[0].is_ascii_uppercase()
            || !up
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            || IGNORE_UPPER.contains(&up.as_str())
            || is_rule_or_playbook_code(&up)
            || should_suppress_ambiguous_bare_ticker(&folded_prompt, &folded_words, idx, &up)
        {
            continue;
        }
        let was_all_upper = raw_word
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        let has_digit = up.bytes().any(|b| b.is_ascii_digit());
        let has_ascii_vowel = up
            .bytes()
            .any(|b| matches!(b, b'A' | b'E' | b'I' | b'O' | b'U' | b'Y'));
        if was_all_upper
            || has_digit
            || !has_ascii_vowel
            || KNOWN_VOWEL_VN_TICKERS.contains(&up.as_str())
        {
            return Some(up);
        }
    }
    None
}

/// Extracts ALL distinct VN ticker tokens from a full user sentence in order of appearance,
/// preserving Pass-2 Vietnamese markers (`"@FPT"`, `"mã M10"`, `"mã S99"`) and Layer-3 concept suppression.
pub(crate) fn extract_all_vn_ticker_tokens(
    user_prompt: &str,
    keep_exchange_prefix: bool,
) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let push_unique = |list: &mut Vec<String>, tk: String| {
        let bare = tk.split(':').next_back().unwrap_or(&tk).to_owned();
        if !list
            .iter()
            .any(|ex| ex.split(':').next_back().unwrap_or(ex) == bare)
        {
            list.push(tk);
        }
    };

    let folded_prompt = fold_vn_ascii(user_prompt);
    let raw_words: Vec<&str> = user_prompt
        .split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    ',' | '.' | ';' | '?' | '!' | '(' | ')' | '"' | '\'' | '`' | '/' | '*'
                )
        })
        .filter(|s| !s.is_empty())
        .collect();
    let folded_words: Vec<String> = raw_words.iter().map(|w| fold_vn_ascii(w)).collect();

    for (idx, raw_word) in raw_words.iter().enumerate() {
        let clean_word = raw_word.strip_prefix('@').unwrap_or(raw_word);
        // 1. Explicit `EXCHANGE:SYMBOL` (including `@HOSE:FPT`)
        if let Some((ex, right)) = clean_word.split_once(':') {
            let ex_up = ex.to_ascii_uppercase();
            let sym_up = right.to_ascii_uppercase();
            if matches!(ex_up.as_str(), "HOSE" | "HNX" | "UPCOM" | "INDEX")
                && (3..=10).contains(&sym_up.len())
                && sym_up.as_bytes()[0].is_ascii_uppercase()
                && sym_up.chars().all(|c| c.is_ascii_alphanumeric())
            {
                let tk = if keep_exchange_prefix {
                    format!("{ex_up}:{sym_up}")
                } else {
                    sym_up
                };
                push_unique(&mut found, tk);
                continue;
            }
        }
        // 2. Explicit `@<SYM>`, `"mã <SYM>"` or `"cổ phiếu <SYM>"` (preserves `@FPT`, `M10`, `S99`, `DT4`)
        let is_at = raw_word.starts_with('@') && !clean_word.contains('@');
        let after_marker = is_at
            || (idx >= 1 && raw_words[idx - 1].eq_ignore_ascii_case("mã"))
            || (idx >= 2 && folded_words[idx - 2] == "co" && folded_words[idx - 1] == "phieu");
        if after_marker {
            let phrase = if is_at {
                format!("@{clean_word}")
            } else if idx >= 2 && folded_words[idx - 2] == "co" && folded_words[idx - 1] == "phieu"
            {
                format!("cổ phiếu {raw_word}")
            } else {
                format!("mã {raw_word}")
            };
            if let Some(tk) = extract_vn_ticker_token_impl(&phrase, keep_exchange_prefix, false) {
                push_unique(&mut found, tk);
                continue;
            }
        }
        // 3. Standalone Pass-3 candidate with full-sentence Layer-3 concept suppression
        if raw_word.is_ascii() {
            let up = raw_word.to_ascii_uppercase();
            if should_suppress_ambiguous_bare_ticker(&folded_prompt, &folded_words, idx, &up) {
                continue;
            }
            if AMBIGUOUS_CONCEPT_VN_TICKERS.contains(&up.as_str()) {
                let was_all_upper = raw_word
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
                let has_digit = up.bytes().any(|b| b.is_ascii_digit());
                let has_ascii_vowel = up
                    .bytes()
                    .any(|b| matches!(b, b'A' | b'E' | b'I' | b'O' | b'U' | b'Y'));
                if was_all_upper || has_digit || !has_ascii_vowel {
                    push_unique(&mut found, up);
                }
            } else if let Some(tk) =
                extract_vn_ticker_token_impl(raw_word, keep_exchange_prefix, true)
            {
                push_unique(&mut found, tk);
            }
        }
    }
    found
}
