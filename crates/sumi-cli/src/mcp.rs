//! JSON-RPC 2.0 stdio MCP Server (`sumi-mcp`, `protocolVersion = "2025-03-26"`).
//!
//! Exposes 20 quantitative tools (`5` `v3.1.0` `KT01` workstation tools preserved 100% intact +
//! `15` `< 6 KB` `Sumi Agent` `v3.3.1` Unified QMV × Medio × Nukida × PIT-BCTC tools) to `agy acp`, Yumeko
//! agents, Claude, and Codex.

use std::io::{self, BufRead, Write};
use std::path::Path;

use serde_json::{Value, json};

use crate::agent_tools::{MAX_AGENT_MCP_BYTES, dispatch_agent_mcp_tool};
use crate::engine::{
    BacktestCliParams, ScreenCliParams, analyze_kt01_headless, compute_breadth_rrg_headless,
    export_kt01_headless, run_backtest_headless, run_mtf_screen_headless,
};

pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
pub const MCP_SERVER_NAME: &str = "sumi-mcp";

/// Starts a blocking line-delimited JSON-RPC 2.0 MCP server on stdin/stdout.
pub fn run_stdio_mcp_server() -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line_res in stdin.lock().lines() {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = handle_jsonrpc_line(trimmed, None, None) {
            writeln!(out, "{resp}")?;
            out.flush()?;
        }
    }
    Ok(())
}

/// Processes a single JSON-RPC 2.0 request line and returns `Some(response_json)` for requests
/// (or `None` for notifications without an `id`).
pub fn handle_jsonrpc_line(
    line: &str,
    market_db_override: Option<&Path>,
    data_dir_override: Option<&Path>,
) -> Option<String> {
    let req: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(err) => {
            return Some(
                json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {err}") }
                })
                .to_string(),
            );
        }
    };

    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    if id.is_none() && method.starts_with("notifications/") {
        return None;
    }
    let req_id = id.unwrap_or(Value::Null);

    let response = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": MCP_SERVER_NAME,
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        }),
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {}
        }),
        "tools/list" => {
            let blind_lock_active = std::env::var("SUMI_BLIND_LOCK")
                .ok()
                .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
            let tools = if blind_lock_active {
                let all = mcp_tool_definitions();
                let filtered: Vec<Value> = all
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|t| {
                        matches!(
                            t.get("name").and_then(Value::as_str).unwrap_or(""),
                            "sumi_knowledge_search"
                                | "sumi_skill_view"
                                | "sumi_skill_propose_evolution"
                                | "sumi_propose_trade_plan_overlay"
                        )
                    })
                    .collect();
                Value::Array(filtered)
            } else {
                mcp_tool_definitions()
            };
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "tools": tools
                }
            })
        }
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            // FIX-05 Anti-Spoiler Guard: when `SUMI_BLIND_LOCK=1`, strictly block raw-DB market lookup tools!
            let blind_lock_active = std::env::var("SUMI_BLIND_LOCK")
                .ok()
                .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
            let is_blind_blocked_tool = !matches!(
                name,
                "sumi_knowledge_search"
                    | "sumi_skill_view"
                    | "sumi_skill_propose_evolution"
                    | "sumi_propose_trade_plan_overlay"
            );
            if blind_lock_active && is_blind_blocked_tool {
                return Some(
                    json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{
                                "type": "text",
                                "text": format!(
                                    "BLIND_DRILL_LOCK: Công cụ `{name}` bị khóa khi SUMI_BLIND_LOCK=1 để chống lộ danh tính mã thật (Anti-Spoiler). Chỉ sử dụng gói JSON ẩn danh `MÃ ẨN` đã cung cấp!"
                                )
                            }],
                            "isError": true
                        }
                    })
                    .to_string(),
                );
            }
            match dispatch_tool(name, &args, market_db_override, data_dir_override) {
                Ok(payload) => {
                    let (text_out, bounded_structured) =
                        encode_valid_bounded_mcp_json(&payload, MAX_AGENT_MCP_BYTES);
                    json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [
                                {
                                    "type": "text",
                                    "text": text_out
                                }
                            ],
                            "structuredContent": bounded_structured,
                            "isError": false
                        }
                    })
                }
                Err(msg) => json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "content": [{ "type": "text", "text": msg }],
                        "isError": true
                    }
                }),
            }
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {other}")
            }
        }),
    };

    Some(response.to_string())
}

pub fn mcp_tool_definitions() -> Value {
    json!([
        // ====================================================================
        // 5 Legacy Sumi v3.1.0 KT01 Tools (100% Backwards-Compatible)
        // ====================================================================
        {
            "name": "sumi_kt01_analyze_symbol",
            "description": "Đánh giá cổng xác nhận kỹ thuật KT01 (1W/1D/1H + QMV Blackbox thật vs OHLCV Proxy + mức SL/TP1/TP2 chuẩn hóa VND & kVND, advisory_only = true).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ticker": { "type": "string", "description": "Mã cổ phiếu (VD: HOSE:FPT hoặc FPT)" },
                    "as_of": { "type": "string", "description": "Ngày chốt Point-in-Time tùy chọn (YYYY-MM-DD)" }
                },
                "required": ["ticker"]
            }
        },
        {
            "name": "sumi_mtf_screen",
            "description": "Quét đa khung thời gian (1W + 1D) trên bộ 123 tín hiệu kỹ thuật QMV kết hợp Hộp đen QMV thật (`qmv_real`) & định giá DN01 (`P/E`, `ROE`) theo mốc `as_of`.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scope": { "type": "string", "description": "ALL_VN | QMV60 | QMV30 | HOSE | HNX | UPCOM", "default": "QMV60" },
                    "signal_ids": { "type": "array", "items": { "type": "string" } },
                    "min_health_score": { "type": "number" },
                    "as_of": { "type": "string", "description": "Ngày chốt Point-in-Time tùy chọn (YYYY-MM-DD)" },
                    "weekly_regime": { "type": "string", "description": "uptrend | downtrend" },
                    "only_money_in": { "type": "boolean", "default": false, "description": "Chỉ lọc mã có Dòng tiền Vào hôm nay trên Hộp đen QMV thật" },
                    "min_tmc": { "type": "number", "description": "Ngưỡng tối thiểu TMC từ Hộp đen QMV thật" },
                    "max_pe": { "type": "number", "description": "Trần P/E tối đa (DN01 / cache)" },
                    "min_roe": { "type": "number", "description": "Sàn ROE % tối thiểu (DN01 / cache)" },
                    "limit": { "type": "integer", "default": 25 }
                }
            }
        },
        {
            "name": "sumi_run_backtest",
            "description": "Kiểm định chiến lược định lượng QMV (qmv_s1..qmv_s6, sma_ema, rsi_mean_rev, macd, bb_squeeze, donchian_atr) tuân thủ luật T+2 và biên độ trần/sàn Việt Nam.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ticker": { "type": "string" },
                    "preset": { "type": "string", "default": "qmv_s1" },
                    "interval": { "type": "string", "default": "1D" },
                    "initial_cash": { "type": "number", "default": 500000000 },
                    "from_date": { "type": "string" },
                    "to_date": { "type": "string" }
                },
                "required": ["ticker"]
            }
        },
        {
            "name": "sumi_market_breadth_rrg",
            "description": "Tính độ rộng thị trường (Adv/Dec, %>MA20, %>EMA50, VN30 buy-flow) và tọa độ 4 góc phần tư RRG (Leading/Weakening/Lagging/Improving) theo mốc as_of.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "as_of": { "type": "string", "description": "Ngày chốt Point-in-Time tùy chọn (YYYY-MM-DD)" }
                }
            }
        },
        {
            "name": "sumi_export_kt01_verdict",
            "description": "Xuất gói bằng chứng kỹ thuật KT01GateVerdictV1 + TechnicalEvidenceBundleV1 (.json + .md có ký SHA-256, advisory_only = true) sang kho Sumi và tùy chọn dropzone Yumeko.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ticker": { "type": "string" },
                    "as_of": { "type": "string" },
                    "copy_to_yumeko_dropzone": { "type": "boolean", "default": true }
                },
                "required": ["ticker"]
            }
        },
        // ====================================================================
        // 15 Sumi Agent v3.3.1 Bounded (< 6 KB) Quantitative Tools
        // ====================================================================
        {
            "name": "sumi_market_topdown_radar",
            "description": "Trạm Radar Thượng nguồn (<6KB): Độ rộng Hộp đen BBS20/50/200, trần tỷ trọng 3/3..0/3, Ma trận 9 Quả Bóng + Ô Trà đá và Báo động Đỏ Đổi gác.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "as_of": { "type": "string", "description": "YYYY-MM-DD tùy chọn" }
                }
            }
        },
        {
            "name": "sumi_symbol_6step_diagnosis",
            "description": "Phiếu khám hợp nhất 6 bước QMV × Medio Keylevel × Nukida 123BO (<6KB) kèm Cổng Không được chết, M-Score và kịch bản Entry/SL/TP có R:R > 1.0.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "interval": { "type": "string", "default": "1D" },
                    "as_of": { "type": "string" },
                    "blind_alias": { "type": "string" }
                },
                "required": ["symbol"]
            }
        },
        {
            "name": "sumi_symbol_fox_dna",
            "description": "Hồ sơ tính nết lịch sử Fox DNA (<6KB): phân lớp DT1/DT2/DT3/Trà đá/Bo cung, tỷ lệ Breakout thật vs Bull-trap T+3, Optimal Fixed R (MFE) và MA/dao động nhạy nhất.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "as_of": { "type": "string" }
                },
                "required": ["symbol"]
            }
        },
        {
            "name": "sumi_screener_scan",
            "description": "Quét nhanh Top ứng viên (<6KB) lọc tự động mã Bo cung, ưu tiên Hộp đen >=3★, CHoCH Medio hoặc 123BO Nukida theo ô 9 Quả Bóng.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ball_filter": { "type": "string" },
                    "preset_or_rules": { "type": "string" },
                    "as_of": { "type": "string" },
                    "limit": { "type": "integer", "default": 12 }
                }
            }
        },
        {
            "name": "sumi_strategy_fit_ranker",
            "description": "Kiểm định nhanh & xếp hạng khách quan cả 11 Playbook S1..S11 kèm Optimal Fixed R ngay trên mã đang xét (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "interval": { "type": "string", "default": "1D" },
                    "as_of": { "type": "string" }
                },
                "required": ["symbol"]
            }
        },
        {
            "name": "sumi_propose_trade_plan_overlay",
            "description": "Lập kế hoạch lệnh thích ứng sàn (Cơ sở T+2 chia 3 lô 1/3 lô 100 kiểm cổng R:R > 1.0, hoặc VN30F1M/Crypto T+0 1% NAV) kèm Action Chip vẽ lên biểu đồ.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "strategy_id": { "type": "string", "default": "S10" },
                    "side": { "type": "string", "default": "LONG" },
                    "entry_price": { "type": "number" },
                    "stop_loss": { "type": "number" },
                    "tp1": { "type": "number" },
                    "tp2": { "type": "number" },
                    "account_equity": { "type": "number", "default": 500000000 }
                },
                "required": ["symbol"]
            }
        },
        {
            "name": "sumi_backtest_run",
            "description": "Chạy Backtest sổ cái đa lô T+2, Đảo kho 6 phần hoặc Phái sinh T+0 2 chiều S11 kèm bảng Max R (MFE) & Worst Trades (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "playbook": { "type": "string", "default": "S10" },
                    "interval": { "type": "string", "default": "1D" },
                    "six_part_inventory": { "type": "boolean", "default": false }
                },
                "required": ["symbol"]
            }
        },
        {
            "name": "sumi_wfo_and_ablation",
            "description": "Chạy kiểm định Walk-Forward 5-Fold ngoài mẫu + Tách lớp 5 biến thể Ablation từ RAM (0-byte ghi đĩa mặc định cho Read-Only Chat; chỉ lưu bằng chứng WFO khi persist_run = true) (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "playbook": { "type": "string", "default": "S10" },
                    "folds": { "type": "integer", "default": 5 },
                    "persist_run": { "type": "boolean", "default": false, "description": "Ghi bản ghi WFO vào sumi_agent_memory.sqlite để thăng cấp Learned Skill (mặc định false: 0-byte ghi đĩa)." }
                },
                "required": ["symbol"]
            }
        },
        {
            "name": "sumi_compare_with_user",
            "description": "Đấu trường Đối chiếu Bạn vs. Sumi Agent dưới cùng vốn/phí/thuế/T+2 (tự động ưu tiên lịch sử khớp lệnh thật 2021–2026 khi có sẵn), tách riêng lỗi Vào sai quy tắc chuẩn Nukida (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "user_playbook": { "type": "string", "default": "S4" },
                    "agent_playbook": { "type": "string", "default": "S10" },
                    "as_of": { "type": "string" },
                    "use_real_history": { "type": "boolean", "default": true }
                },
                "required": ["symbol"]
            }
        },
        {
            "name": "sumi_dojo_step_session",
            "description": "Tự thực hành đề thi mù Dojo khóa cứng <= cutoff, chấm điểm R-Multiple & Kỷ luật 0-100đ, tự ghi Lesson Candidate khi điểm < 80 (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "theme": { "type": "string", "default": "unified_tam_hop_123bo" },
                    "autonomous_scenarios": { "type": "integer", "default": 3 }
                }
            }
        },
        {
            "name": "sumi_knowledge_search",
            "description": "Tìm kiếm toàn văn SQLite FTS5 unicode61 trên trọn kho Toàn thư QMV + Medio + Nukida và bài giảng chi tiết (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "module": { "type": "string" },
                    "limit": { "type": "integer", "default": 5 }
                },
                "required": ["query"]
            }
        },
        {
            "name": "sumi_skill_view",
            "description": "Đọc danh mục hoặc nội dung chi tiết SKILL.md của 14 Kỹ năng Gốc (Canonical) và Kỹ năng Thực nghiệm (Learned) (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "skill_name": { "type": "string" }
                }
            }
        },
        {
            "name": "sumi_memory_recall_and_record",
            "description": "Truy xuất ký ức PIT-gated (resolved_date <= as_of) hoặc ghi nhận luận điểm giao dịch mới để hậu kiểm T+3/T+5/T+20 (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "default": "recall" },
                    "symbol": { "type": "string" },
                    "as_of": { "type": "string", "default": "2099-12-31" },
                    "strategy_id": { "type": "string" },
                    "stance": { "type": "string" },
                    "thesis_summary": { "type": "string" }
                }
            }
        },
        {
            "name": "sumi_skill_propose_evolution",
            "description": "Đề xuất Learned Skill mới vào hàng đợi chờ duyệt — bắt buộc đính kèm wfo_run_id đạt N>=30, WFE>=50% và không vi phạm CONSTITUTION.md (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "skill_name": { "type": "string" },
                    "wfo_run_id": { "type": "string" },
                    "patch_markdown": { "type": "string" }
                },
                "required": ["skill_name", "wfo_run_id", "patch_markdown"]
            }
        },
        {
            "name": "sumi_pit_bctc_and_armed_orders",
            "description": "Truy vấn BCTC Quý Point-in-Time nhân quả (IAS-33 EPS/ROE YoY, Thông tư 96/2020 +45d/+60d/+90d), cổng U6 chống pha loãng giấy & Tờ Lệnh Sáng T+1 (armedNextSessionOrders) của CAND_Q/CAND_K — bị khóa tuyệt đối khi SUMI_BLIND_LOCK=1 (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string", "description": "Mã kiểm tra BCTC PIT (VD: HOSE:FPT)" },
                    "as_of": { "type": "string", "description": "Ngày neo nhân quả YYYY-MM-DD (tùy chọn)" },
                    "max_orders": { "type": "integer", "default": 6 },
                    "use_yumeko_qmv_real": { "type": "boolean", "description": "Bật/tắt nạp chuỗi Hộp đen thật qmv_real từ Yumeko (tùy chọn, mặc định theo cấu hình)" }
                }
            }
        },
        {
            "name": "sumi_user_real_portfolio",
            "description": "Đọc Khiên Bảo Vệ Danh Mục Thật Read-Only (NAV, tiền mặt thật, giá vốn Engine A, tỷ trọng % NAV, khoảng cách Stop-Loss Keylevel & bảng hiệu suất 2021..2026) — khóa kín khi SUMI_BLIND_LOCK=1 (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "as_of": { "type": "string", "description": "Ngày neo nhân quả YYYY-MM-DD (tùy chọn)" }
                }
            }
        },
        {
            "name": "sumi_user_trade_history_forensics",
            "description": "Giải phẫu tự động lịch sử khớp lệnh thật 2021–2026 bằng Ánh xạ 2 Mặt Phẳng Giá (Dual-Plane), bóc tách 10 nhãn tật xấu M01..M10 (PIT <= as_of) & tổng học phí rò rỉ kỷ luật VND — khóa kín khi SUMI_BLIND_LOCK=1 (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "as_of": { "type": "string", "description": "Ngày neo nhân quả PIT YYYY-MM-DD" },
                    "year": { "type": "integer", "description": "Lọc theo năm (2021..2026)" },
                    "symbol": { "type": "string", "description": "Lọc theo mã cổ phiếu (VD: HPG, FPT)" },
                    "mistake_code": { "type": "string", "description": "Lọc theo mã bệnh M01..M10" },
                    "limit": { "type": "integer", "default": 5 }
                }
            }
        },
        {
            "name": "sumi_pretrade_mistake_guard",
            "description": "Còi Gác Cổng Ký Ức (< 10ms): đối chiếu mã định mua + tỷ trọng danh mục thật (trần 20% NAV) với lịch sử lỗi 2021–2026 để cảnh báo vết xe đổ bằng số liệu tiền thật — khóa kín khi SUMI_BLIND_LOCK=1 (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "side": { "type": "string", "default": "BUY" },
                    "entry_price": { "type": "number" },
                    "stop_loss": { "type": "number" },
                    "target_price": { "type": "number" },
                    "quantity": { "type": "number" },
                    "nine_ball_ceiling": { "type": "string", "description": "Optional override; omit to auto-compute live causal QMV 9-Ball ceiling" },
                    "guard_change_alert": { "type": "boolean", "description": "Optional override; omit to auto-compute live Đổi gác alert" },
                    "as_of": { "type": "string" }
                },
                "required": ["symbol"]
            }
        },
        {
            "name": "sumi_routine_and_checklist",
            "description": "Quản lý Lịch nhắc Sàn VN (VIETNAM_HOLIDAYS_V1, UTC+7: 08:40 / Tĩnh tâm 09:00–14:45 / 15:10 Phản tư 5s & Dojo / CN 20:00), Chuỗi Ngày Kỷ Luật 🔥 & đặt lịch ngôn ngữ tự nhiên — khóa kín khi SUMI_BLIND_LOCK=1 (<6KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["status", "complete_step", "checkin_5s", "add_reminder", "dismiss_reminder", "update_prefs"],
                        "default": "status"
                    },
                    "step": { "type": "string", "description": "step1 | step2 | step3 | all_morning | dojo_done" },
                    "choice": { "type": "string", "description": "A_PLANNED | B_FOMO | C_IMPULSE" },
                    "prompt": { "type": "string", "description": "Câu đặt lịch tự nhiên (VD: Sáng mai 08:45 nhắc tôi hạ 1/2 SSI nếu thủng 26)" },
                    "symbol": { "type": "string" },
                    "when_ict": { "type": "string" },
                    "reminder_id": { "type": "string" },
                    "nine_ball_ceiling": { "type": "string", "description": "Optional override; omit to auto-compute live causal QMV 9-Ball ceiling" },
                    "guard_change_alert": { "type": "boolean", "description": "Optional override; omit to auto-compute live Đổi gác alert" },
                    "calm_mode_intraday": { "type": "boolean" },
                    "macos_notifications_enabled": { "type": "boolean" },
                    "telegram_notifications_enabled": { "type": "boolean" }
                }
            }
        }
    ])
}

/// Guarantees every MCP tool response (`20/20` tools) serializes to **100% valid JSON**
/// strictly `<= max_bytes` (`BUG-V32-012`), never slicing mid-token.
fn shrink_json_value_step(v: &mut Value, max_arr_len: usize, max_str_bytes: usize) {
    match v {
        Value::Array(arr) => {
            if arr.len() > max_arr_len {
                arr.truncate(max_arr_len);
            }
            for item in arr.iter_mut() {
                shrink_json_value_step(item, max_arr_len, max_str_bytes);
            }
        }
        Value::Object(map) => {
            for (_, val) in map.iter_mut() {
                shrink_json_value_step(val, max_arr_len, max_str_bytes);
            }
        }
        Value::String(s) if s.len() > max_str_bytes => {
            let mut cut = max_str_bytes.saturating_sub(4);
            while cut > 0 && !s.is_char_boundary(cut) {
                cut -= 1;
            }
            s.truncate(cut);
            s.push('…');
        }
        _ => {}
    }
}

fn encode_valid_bounded_mcp_json(payload: &Value, max_bytes: usize) -> (String, Value) {
    let initial = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_owned());
    if initial.len() <= max_bytes {
        return (initial, payload.clone());
    }
    let mut working = payload.clone();
    for (arr_cap, str_cap) in [(16, 2400), (10, 1200), (6, 600), (3, 240), (1, 120)] {
        shrink_json_value_step(&mut working, arr_cap, str_cap);
        let candidate = serde_json::to_string(&working).unwrap_or_else(|_| "{}".to_owned());
        if candidate.len() <= max_bytes {
            return (candidate, working);
        }
    }
    let fallback = json!({
        "truncatedForMcpBudget": true,
        "advisoryOnly": true,
        "note": "Payload exceeded 6KB MCP budget and was compacted safely."
    });
    (fallback.to_string(), fallback)
}

fn compact_kt01_verdict_value(mut v: Value) -> Value {
    if let Some(obj) = v.as_object_mut() {
        obj.remove("evidenceBundle");
        obj.remove("candleSeries");
        if let Some(Value::Array(arr)) = obj.get_mut("rationaleBullets")
            && arr.len() > 6
        {
            arr.truncate(6);
        }
    }
    v
}

fn dispatch_tool(
    name: &str,
    args: &Value,
    market_db_override: Option<&Path>,
    data_dir_override: Option<&Path>,
) -> Result<Value, String> {
    match name {
        "sumi_kt01_analyze_symbol" => {
            let ticker = args
                .get("ticker")
                .or_else(|| args.get("symbol"))
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu tham số bắt buộc `ticker`".to_owned())?;
            let as_of = args.get("as_of").and_then(Value::as_str);
            let out = analyze_kt01_headless(ticker, as_of, market_db_override, None)?;
            let recal_v3 = out
                .verdict
                .evidence_bundle
                .as_ref()
                .and_then(|eb| eb.raw_qmv_signals.get("recalibrated_bb_v3"))
                .cloned();
            let verdict_val = compact_kt01_verdict_value(
                serde_json::to_value(&out.verdict).map_err(|e| e.to_string())?,
            );
            let td = &out.topdown_context;
            Ok(json!({
                "verdict": verdict_val,
                "topdownSummary": {
                    "symbol": td.symbol,
                    "effectiveAsOf": td.effective_as_of,
                    "flowProvenance": td.flow_provenance,
                    "inPersonalWatchlist": td.dm01_yumeko_watchlist.is_some(),
                    "portfolioHolding": td.dm01_real_holding,
                    "qmvBlackbox": td.hp01_blackbox,
                    "recalibratedBbV3": recal_v3,
                    "latestValuation": td.dn01_valuations.first(),
                    "safetyAudit": td.dn01_safety_audit,
                    "vm01MarketSentiment": td.vm01_market.market_sentiment,
                    "vm01Bbm05": td.vm01_market.market_bbm_05,
                    "vm01Bbm20": td.vm01_market.market_bbm_20,
                }
            }))
        }
        "sumi_mtf_screen" => {
            let scope = args
                .get("scope")
                .and_then(Value::as_str)
                .unwrap_or("QMV60")
                .to_owned();
            let signal_ids = args
                .get("signal_ids")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let min_health_score = args.get("min_health_score").and_then(Value::as_f64);
            let as_of = args
                .get("as_of")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let weekly_regime = args
                .get("weekly_regime")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let only_money_in = args
                .get("only_money_in")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let min_tmc = args.get("min_tmc").and_then(Value::as_f64);
            let max_pe = args.get("max_pe").and_then(Value::as_f64);
            let min_roe = args.get("min_roe").and_then(Value::as_f64);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map_or(12, |n| (n as usize).clamp(1, 15));
            let mut res = run_mtf_screen_headless(
                &ScreenCliParams {
                    scope,
                    signal_ids,
                    min_health_score,
                    as_of,
                    weekly_regime,
                    only_money_in,
                    min_tmc,
                    max_pe,
                    min_roe,
                    limit,
                },
                market_db_override,
            )?;
            for row in &mut res.rows {
                if row.matched_signals.len() > 3 {
                    row.matched_signals.truncate(3);
                }
            }
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "sumi_run_backtest" => {
            let ticker = args
                .get("ticker")
                .or_else(|| args.get("symbol"))
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu tham số bắt buộc `ticker`".to_owned())?
                .to_owned();
            let preset = args
                .get("preset")
                .and_then(Value::as_str)
                .unwrap_or("qmv_s1")
                .to_owned();
            let interval = args
                .get("interval")
                .and_then(Value::as_str)
                .unwrap_or("1D")
                .to_owned();
            let initial_cash = args
                .get("initial_cash")
                .and_then(Value::as_f64)
                .unwrap_or(500_000_000.0);
            let from_date = args
                .get("from_date")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let to_date = args
                .get("to_date")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let res = run_backtest_headless(
                &BacktestCliParams {
                    ticker,
                    preset,
                    interval,
                    initial_cash,
                    from_date,
                    to_date,
                },
                market_db_override,
            )?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "sumi_market_breadth_rrg" => {
            let as_of = args.get("as_of").and_then(Value::as_str);
            let snap = compute_breadth_rrg_headless(as_of, market_db_override)?;
            let mut snap_val = serde_json::to_value(&snap).map_err(|e| e.to_string())?;
            if let Some(obj) = snap_val.as_object_mut() {
                for key in ["rrgPoints", "rrg_points", "points", "symbols"] {
                    if let Some(Value::Array(pts)) = obj.get_mut(key) {
                        let total_pts = pts.len();
                        pts.truncate(12);
                        obj.insert("totalRrgSymbols".to_owned(), json!(total_pts));
                    }
                }
            }
            Ok(snap_val)
        }
        "sumi_export_kt01_verdict" => {
            let ticker = args
                .get("ticker")
                .or_else(|| args.get("symbol"))
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu tham số bắt buộc `ticker`".to_owned())?;
            let as_of = args.get("as_of").and_then(Value::as_str);
            let copy_drop = args
                .get("copy_to_yumeko_dropzone")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let receipt = export_kt01_headless(
                ticker,
                as_of,
                copy_drop,
                market_db_override,
                data_dir_override,
            )?;
            let mut rec_val = serde_json::to_value(receipt).map_err(|e| e.to_string())?;
            if let Some(obj) = rec_val.as_object_mut()
                && let Some(v) = obj.remove("verdict")
            {
                obj.insert("verdict".to_owned(), compact_kt01_verdict_value(v));
            }
            Ok(rec_val)
        }
        agent_tool => {
            dispatch_agent_mcp_tool(agent_tool, args, market_db_override, data_dir_override)
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use sumi_data::{Adjustment, Interval, OhlcvBar, SeriesKey, SqliteMarketStore, SymbolKey};

    use super::*;

    #[test]
    fn mcp_jsonrpc_preserves_5_legacy_tools_and_exposes_14_bounded_agent_tools() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("sumi_market.db");
        let store = SqliteMarketStore::open(&db_path).unwrap();
        let sym = SymbolKey::new("HOSE", "FPT").unwrap();
        let base_ms = NaiveDate::from_ymd_opt(2025, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let bars: Vec<OhlcvBar> = (0..220_i64)
            .map(|i| {
                let wave = ((i as f64) * 0.25).sin() * 1_800.0;
                let p = 110_000.0 + (i as f64) * 180.0 + wave;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    p - 300.0,
                    p + 900.0,
                    p - 800.0,
                    p + 200.0,
                    1_500_000.0 + (i % 7) as f64 * 250_000.0,
                )
            })
            .collect();
        store
            .upsert_bars(
                &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                &bars,
                "seed",
                Some(true),
            )
            .unwrap();

        // 1. initialize
        let init_resp: Value = serde_json::from_str(
            &handle_jsonrpc_line(
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
                Some(&db_path),
                Some(tmp.path()),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(init_resp["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);
        assert_eq!(init_resp["result"]["serverInfo"]["name"], MCP_SERVER_NAME);

        // 2. tools/list -> 5 legacy + 15 quantitative + 4 Personal Coach = 24 tools!
        let list_resp: Value = serde_json::from_str(
            &handle_jsonrpc_line(
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
                Some(&db_path),
                Some(tmp.path()),
            )
            .unwrap(),
        )
        .unwrap();
        let tools_arr = list_resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools_arr.len(), 24);
        assert_eq!(
            sumi_agent_acp::PermissionPolicy::SUMI_MCP_TOOLS.len(),
            24,
            "PermissionPolicy allowlist must match all 24 MCP tools 1-to-1"
        );
        for t in tools_arr {
            let tname = t["name"].as_str().unwrap();
            assert!(
                sumi_agent_acp::PermissionPolicy::SUMI_MCP_TOOLS.contains(&tname),
                "MCP tool `{tname}` missing from PermissionPolicy::SUMI_MCP_TOOLS!"
            );
        }

        // 3. Legacy v3.1.0 tool `sumi_kt01_analyze_symbol` works identically
        let call_resp: Value = serde_json::from_str(
            &handle_jsonrpc_line(
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"sumi_kt01_analyze_symbol","arguments":{"ticker":"HOSE:FPT"}}}"#,
                Some(&db_path),
                Some(tmp.path()),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(call_resp["result"]["isError"], false);
        assert_eq!(
            call_resp["result"]["structuredContent"]["verdict"]["advisoryOnly"],
            true
        );

        // 4. Legacy `sumi_export_kt01_verdict` works identically
        let exp_resp: Value = serde_json::from_str(
            &handle_jsonrpc_line(
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"sumi_export_kt01_verdict","arguments":{"ticker":"HOSE:FPT","copy_to_yumeko_dropzone":false}}}"#,
                Some(&db_path),
                Some(tmp.path()),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(exp_resp["result"]["isError"], false);

        // 5. Verify new Sumi Agent tools execute cleanly AND respect `< 6 KB` (`<= 6_000` bytes)!
        for (req_id, call_json) in [
            (
                10,
                r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"sumi_symbol_6step_diagnosis","arguments":{"symbol":"HOSE:FPT"}}}"#,
            ),
            (
                11,
                r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"sumi_strategy_fit_ranker","arguments":{"symbol":"HOSE:FPT"}}}"#,
            ),
            (
                12,
                r#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"sumi_propose_trade_plan_overlay","arguments":{"symbol":"HOSE:FPT","strategy_id":"S10"}}}"#,
            ),
            (
                13,
                r#"{"jsonrpc":"2.0","id":13,"method":"tools/call","params":{"name":"sumi_wfo_and_ablation","arguments":{"symbol":"HOSE:FPT","playbook":"S10","folds":5}}}"#,
            ),
            (
                14,
                r#"{"jsonrpc":"2.0","id":14,"method":"tools/call","params":{"name":"sumi_knowledge_search","arguments":{"query":"Keylevel Medio 123BO Nukida"}}}"#,
            ),
            (
                15,
                r#"{"jsonrpc":"2.0","id":15,"method":"tools/call","params":{"name":"sumi_skill_view","arguments":{"skill_name":"unified-qmv-pa-synthesis"}}}"#,
            ),
            (
                16,
                r#"{"jsonrpc":"2.0","id":16,"method":"tools/call","params":{"name":"sumi_dojo_step_session","arguments":{"symbol":"HOSE:FPT","autonomous_scenarios":2}}}"#,
            ),
            (
                17,
                r#"{"jsonrpc":"2.0","id":17,"method":"tools/call","params":{"name":"sumi_compare_with_user","arguments":{"symbol":"HOSE:FPT","user_playbook":"S4","agent_playbook":"S10"}}}"#,
            ),
            (
                18,
                r#"{"jsonrpc":"2.0","id":18,"method":"tools/call","params":{"name":"sumi_pit_bctc_and_armed_orders","arguments":{"symbol":"HOSE:FPT"}}}"#,
            ),
        ] {
            let resp_val: Value = serde_json::from_str(
                &handle_jsonrpc_line(call_json, Some(&db_path), Some(tmp.path())).unwrap(),
            )
            .unwrap();
            assert_eq!(
                resp_val["result"]["isError"], false,
                "Agent MCP call id={req_id} failed: {resp_val}"
            );
            let text_bytes = resp_val["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .len();
            assert!(
                text_bytes <= MAX_AGENT_MCP_BYTES,
                "Agent MCP call id={req_id} exceeded 6KB budget ({text_bytes} bytes)"
            );
        }
    }

    #[test]
    fn empirical_real_sumi_market_db_end_to_end_verification_if_present() {
        let ws_db = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .map(|r| r.join("data").join("cache").join("sumi_market.db"));
        let Some(real_db) = ws_db.filter(|p| p.is_file()) else {
            return;
        };

        // Isolated TempDir for agent_brain so real user directories are NEVER touched in tests (`AGENTS.md`)
        let tmp = tempfile::tempdir().unwrap();

        for (id, call_line) in [
            (
                101,
                r#"{"jsonrpc":"2.0","id":101,"method":"tools/call","params":{"name":"sumi_market_topdown_radar","arguments":{}}}"#,
            ),
            (
                102,
                r#"{"jsonrpc":"2.0","id":102,"method":"tools/call","params":{"name":"sumi_symbol_6step_diagnosis","arguments":{"symbol":"HOSE:FPT"}}}"#,
            ),
            (
                103,
                r#"{"jsonrpc":"2.0","id":103,"method":"tools/call","params":{"name":"sumi_symbol_fox_dna","arguments":{"symbol":"HNX:SHS"}}}"#,
            ),
            (
                104,
                r#"{"jsonrpc":"2.0","id":104,"method":"tools/call","params":{"name":"sumi_strategy_fit_ranker","arguments":{"symbol":"HOSE:FPT"}}}"#,
            ),
            (
                105,
                r#"{"jsonrpc":"2.0","id":105,"method":"tools/call","params":{"name":"sumi_dojo_step_session","arguments":{"symbol":"HOSE:FPT","autonomous_scenarios":3}}}"#,
            ),
            (
                106,
                r#"{"jsonrpc":"2.0","id":106,"method":"tools/call","params":{"name":"sumi_compare_with_user","arguments":{"symbol":"HOSE:FPT","user_playbook":"S4","agent_playbook":"S10"}}}"#,
            ),
            (
                107,
                r#"{"jsonrpc":"2.0","id":107,"method":"tools/call","params":{"name":"sumi_pit_bctc_and_armed_orders","arguments":{"symbol":"HOSE:FPT","max_orders":6}}}"#,
            ),
        ] {
            let raw = handle_jsonrpc_line(call_line, Some(&real_db), Some(tmp.path())).unwrap();
            let parsed: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(
                parsed["result"]["isError"], false,
                "Empirical real-DB call {id} failed: {parsed}"
            );
            let txt = parsed["result"]["content"][0]["text"].as_str().unwrap();
            assert!(
                txt.len() <= MAX_AGENT_MCP_BYTES,
                "Empirical real-DB call {id} exceeded 6KB ({})",
                txt.len()
            );
        }
    }

    #[test]
    fn v331_mcp_tool_20_retains_dt3_for_guard_change_alert_and_vetoes_stale_bctc() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("sumi_v331_guard.db");
        let store = SqliteMarketStore::open(&db_path).unwrap();
        let base_ms = NaiveDate::from_ymd_opt(2025, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();

        // Seed 60 dummy PIT rows on unrelated symbols so `pit_universe_populated` is true AND
        // `maybe_auto_hydrate_bundled_pit_bctc` sees `with_raw_vas > 0` without hydrating 76k rows in unit test!
        let mut dummy_rows = Vec::with_capacity(61);
        for k in 0..60_u32 {
            dummy_rows.push(sumi_data::EnrichedPitQuarterRow {
                exchange: "HOSE".to_owned(),
                symbol: format!("SEED{k:02}"),
                fiscal_year: 2025,
                fiscal_quarter: 1,
                fye_month: 12,
                period_end_ms: base_ms + 89 * 86_400_000,
                published_at_ms: Some(base_ms + 120 * 86_400_000),
                public_visible_ts_ms: base_ms + 120 * 86_400_000,
                equity_vnd: Some(1_000_000_000_000.0),
                charter_capital_vnd: Some(500_000_000_000.0),
                share_premium_vnd: Some(0.0),
                npat_parent_vnd: Some(40_000_000_000.0),
                npat_total_vnd: Some(40_000_000_000.0),
                eps_ttm: Some(2_000.0),
                eps_yoy_pct: Some(12.0),
                roe_pct: Some(15.0),
                net_profit_yoy_pct: Some(12.0),
                dilution_pct: Some(0.0),
                source: "unit_test".to_owned(),
            });
        }
        // Target `ZZZ` stopped filing BCTC after Q1/2023 (`> 280d` before 2025-08):
        dummy_rows.push(sumi_data::EnrichedPitQuarterRow {
            exchange: "HOSE".to_owned(),
            symbol: "ZZZ".to_owned(),
            fiscal_year: 2023,
            fiscal_quarter: 1,
            fye_month: 12,
            period_end_ms: NaiveDate::from_ymd_opt(2023, 3, 31)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp_millis(),
            published_at_ms: Some(
                NaiveDate::from_ymd_opt(2023, 4, 25)
                    .unwrap()
                    .and_hms_opt(0, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp_millis(),
            ),
            public_visible_ts_ms: NaiveDate::from_ymd_opt(2023, 4, 25)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp_millis(),
            equity_vnd: Some(1_000_000_000_000.0),
            charter_capital_vnd: Some(500_000_000_000.0),
            share_premium_vnd: Some(0.0),
            npat_parent_vnd: Some(45_000_000_000.0),
            npat_total_vnd: Some(45_000_000_000.0),
            eps_ttm: Some(3_000.0),
            eps_yoy_pct: Some(20.0),
            roe_pct: Some(18.0),
            net_profit_yoy_pct: Some(20.0),
            dilution_pct: Some(0.0),
            source: "unit_test".to_owned(),
        });
        store
            .upsert_enriched_pit_quarterly_fundamentals(&dummy_rows, true, base_ms)
            .unwrap();

        let n_bars = 220_i64;
        // 1. Seed VNINDEX
        let vni_sym = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        let vni_bars: Vec<OhlcvBar> = (0..n_bars)
            .map(|i| {
                let p = 1_220.0 + (i as f64) * 0.4 + ((i as f64) * 0.2).sin() * 6.0;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    p - 2.0,
                    p + 5.0,
                    p - 5.0,
                    p,
                    600_000_000.0,
                )
            })
            .collect();
        store
            .upsert_bars(
                &SeriesKey::new(&vni_sym, Interval::D1, Adjustment::Splits),
                &vni_bars,
                "seed",
                Some(true),
            )
            .unwrap();

        // 2. Seed 4 DT1 liquid leaders (`>= 50,000 VND`, `2M` vol) rolling below SMA20 with `-3.5%` on last bar
        for sym_code in ["ZZZ", "VCB", "HPG", "SSI"] {
            let sk = SymbolKey::new("HOSE", sym_code).unwrap();
            store
                .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                    "HOSE", sym_code, false,
                ))
                .unwrap();
            let bars: Vec<OhlcvBar> = (0..n_bars)
                .map(|i| {
                    let base = 60_000.0 + ((i as f64) * 0.31).sin() * 1_500.0;
                    let c = if i == n_bars - 1 {
                        base * 0.94
                    } else if i >= n_bars - 6 {
                        base * 0.975
                    } else {
                        base
                    };
                    let vol = 2_000_000.0 + ((i % 9) as f64) * 350_000.0;
                    OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        c * 1.01,
                        c * 1.018,
                        c * 0.988,
                        c,
                        vol,
                    )
                })
                .collect();
            for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
                store
                    .upsert_bars(
                        &SeriesKey::new(&sk, Interval::D1, adj),
                        &bars,
                        "seed",
                        Some(true),
                    )
                    .unwrap();
            }
        }

        // 3. Seed 3 DT3 penny stocks (`6,000 VND < 10,000 VND`, `500k` vol) that surged `+12%` over prior 5 bars
        //    (`dt3_prior_hot = 100% >= 48%`) then plunged `-5.5%` on the last bar (`dt3_ret1d <= -2.2%`)!
        for sym_code in ["DLG", "HQC", "ITA"] {
            let sk = SymbolKey::new("HOSE", sym_code).unwrap();
            store
                .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                    "HOSE", sym_code, false,
                ))
                .unwrap();
            let bars: Vec<OhlcvBar> = (0..n_bars)
                .map(|i| {
                    let base = 5_800.0 + ((i as f64) * 0.27).sin() * 220.0;
                    let c = if i == n_bars - 1 {
                        6_350.0 // -5.9% crash from 6_750 on final session
                    } else if i >= n_bars - 5 {
                        6_000.0 + ((i - (n_bars - 6)) as f64) * 150.0 // +12.5% hot surge across prior 5 bars
                    } else {
                        base
                    };
                    let vol = 500_000.0 + ((i % 7) as f64) * 110_000.0;
                    OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        c * 1.008,
                        c * 1.02,
                        c * 0.985,
                        c,
                        vol,
                    )
                })
                .collect();
            for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
                store
                    .upsert_bars(
                        &SeriesKey::new(&sk, Interval::D1, adj),
                        &bars,
                        "seed",
                        Some(true),
                    )
                    .unwrap();
            }
        }

        let raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":201,"method":"tools/call","params":{"name":"sumi_pit_bctc_and_armed_orders","arguments":{"symbol":"HOSE:ZZZ","use_yumeko_qmv_real":false}}}"#,
            Some(&db_path),
            Some(tmp.path()),
        )
        .unwrap();
        assert!(raw.len() <= MAX_AGENT_MCP_BYTES + 2_048);
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["result"]["isError"], false, "MCP failed: {parsed}");
        let txt = parsed["result"]["content"][0]["text"].as_str().unwrap();
        assert!(txt.len() <= MAX_AGENT_MCP_BYTES);
        let payload: Value = serde_json::from_str(txt).unwrap();

        assert_eq!(
            payload["macroRegime"]["guardChangeAlert"], true,
            "MCP tool #20 must retain DT3 tapes so '0/3 Đổi gác' fires when DT3 crashes after hot surge: {payload}"
        );
        assert_eq!(payload["macroRegime"]["nineBallCeiling"], "0/3");
        assert_eq!(payload["macroRegime"]["qmvRealEnabled"], false);
        assert_eq!(
            payload["symbolPitBctc"]["u6Gate"]["u6Passed"], false,
            "Company ZZZ with stale BCTC > 280d must fail U6 gate: {payload}"
        );
        assert_eq!(
            payload["symbolPitBctc"]["u6Gate"]["staleOrMissingBctcVeto"],
            true
        );
    }

    #[test]
    fn wave1_sumi_wfo_and_ablation_defaults_to_zero_byte_readonly_and_persists_only_when_explicit()
    {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("sumi_wfo_ro.db");
        let data_dir = tmp.path().join("isolated_data");
        let store = SqliteMarketStore::open(&db_path).unwrap();
        let sym = SymbolKey::new("HOSE", "FPT").unwrap();
        let base_ms = NaiveDate::from_ymd_opt(2025, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let bars: Vec<OhlcvBar> = (0..180_i64)
            .map(|i| {
                let p = 100_000.0 + (i as f64) * 160.0 + ((i as f64) * 0.22).sin() * 1_400.0;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    p - 250.0,
                    p + 700.0,
                    p - 650.0,
                    p + 150.0,
                    1_400_000.0,
                )
            })
            .collect();
        store
            .upsert_bars(
                &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                &bars,
                "seed",
                Some(true),
            )
            .unwrap();

        // 1. Default call (`persist_run` omitted) MUST NOT create/touch `agent_brain` or `sumi_agent_memory.sqlite`
        let ro_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":301,"method":"tools/call","params":{"name":"sumi_wfo_and_ablation","arguments":{"symbol":"HOSE:FPT","playbook":"S10","folds":5}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let ro_json: Value = serde_json::from_str(&ro_raw).unwrap();
        assert_eq!(ro_json["result"]["isError"], false);
        let ro_payload: Value =
            serde_json::from_str(ro_json["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert!(ro_payload["wfoRunId"].is_null());
        assert_eq!(ro_payload["persisted"], false);
        assert!(
            !data_dir.join("agent_brain").exists(),
            "Read-Only default sumi_wfo_and_ablation must perform 0-byte disk open/write on agent_brain"
        );

        // 2. Explicit `persist_run = true` in Operator mode persists `wfo_...` run ID cleanly
        let rw_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":302,"method":"tools/call","params":{"name":"sumi_wfo_and_ablation","arguments":{"symbol":"HOSE:FPT","playbook":"S10","folds":5,"persist_run":true}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let rw_json: Value = serde_json::from_str(&rw_raw).unwrap();
        assert_eq!(rw_json["result"]["isError"], false);
        let rw_payload: Value =
            serde_json::from_str(rw_json["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert!(
            rw_payload["wfoRunId"]
                .as_str()
                .is_some_and(|s| s.starts_with("wfo_"))
        );
        assert_eq!(rw_payload["persisted"], true);
        assert!(
            data_dir
                .join("agent_brain")
                .join("sumi_agent_memory.sqlite")
                .is_file()
        );
    }

    #[test]
    fn v340_personal_coach_4_new_mcp_tools_stay_under_6kb_and_respect_readonly() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("sumi_v340_mcp.db");
        let data_dir = tmp.path().join("v340_data");
        let store = SqliteMarketStore::open(&db_path).unwrap();
        let sym = SymbolKey::new("HOSE", "FPT").unwrap();
        let base_ms = NaiveDate::from_ymd_opt(2025, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let bars: Vec<OhlcvBar> = (0..120_i64)
            .map(|i| {
                let p = 120_000.0 + (i as f64) * 200.0;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    p - 200.0,
                    p + 500.0,
                    p - 400.0,
                    p,
                    1_800_000.0,
                )
            })
            .collect();
        store
            .upsert_bars(
                &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                &bars,
                "seed",
                Some(true),
            )
            .unwrap();

        for (id, call) in [
            (
                401,
                r#"{"jsonrpc":"2.0","id":401,"method":"tools/call","params":{"name":"sumi_user_real_portfolio","arguments":{}}}"#,
            ),
            (
                402,
                r#"{"jsonrpc":"2.0","id":402,"method":"tools/call","params":{"name":"sumi_user_trade_history_forensics","arguments":{"as_of":"2025-12-31"}}}"#,
            ),
            (
                403,
                r#"{"jsonrpc":"2.0","id":403,"method":"tools/call","params":{"name":"sumi_pretrade_mistake_guard","arguments":{"symbol":"HOSE:FPT","entry_price":145000,"quantity":2000}}}"#,
            ),
            (
                404,
                r#"{"jsonrpc":"2.0","id":404,"method":"tools/call","params":{"name":"sumi_routine_and_checklist","arguments":{"action":"add_reminder","prompt":"Chiều thứ Năm 15:15 nhắc tôi kiểm tra FPT"}}}"#,
            ),
        ] {
            let raw = handle_jsonrpc_line(call, Some(&db_path), Some(&data_dir)).unwrap();
            let v: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(v["result"]["isError"], false, "Tool id={id} failed: {v}");
            let txt = v["result"]["content"][0]["text"].as_str().unwrap();
            assert!(
                txt.len() <= MAX_AGENT_MCP_BYTES,
                "Tool id={id} exceeded 6KB budget: {} bytes",
                txt.len()
            );
            let parsed: Value = serde_json::from_str(txt).unwrap();
            assert_eq!(parsed["advisoryOnly"], true);
        }
    }

    #[test]
    fn v340_mcp_pretrade_guard_and_routine_auto_compute_live_0_3_nine_ball_ceiling() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("sumi_v340_crash_mcp.db");
        let data_dir = tmp.path().join("v340_crash_data");
        let store = SqliteMarketStore::open(&db_path).unwrap();

        let base_ms = NaiveDate::from_ymd_opt(2025, 6, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();

        let vni_sym = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        let vni_bars: Vec<OhlcvBar> = (0..90_i64)
            .map(|i| {
                let idx_px = 1_320.0 - (i as f64) * 3.5;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    idx_px + 4.0,
                    idx_px + 6.0,
                    idx_px - 5.0,
                    idx_px,
                    650_000_000.0,
                )
            })
            .collect();
        store
            .upsert_bars(
                &SeriesKey::new(&vni_sym, Interval::D1, Adjustment::Splits),
                &vni_bars,
                "seed",
                Some(true),
            )
            .unwrap();

        let crash_syms = [
            "ACB", "BID", "CTG", "FPT", "GAS", "HDB", "HPG", "MBB", "MSN", "MWG", "PLX", "POW",
            "SAB", "SHB", "SSI", "STB", "TCB", "VCB",
        ];
        for tk in crash_syms {
            let sym = SymbolKey::new("HOSE", tk).unwrap();
            store
                .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                    "HOSE", tk, false,
                ))
                .unwrap();
            let bars: Vec<OhlcvBar> = (0..90_i64)
                .map(|i| {
                    // Steep crash across entire market + VNINDEX downtrend -> `0/3` (`CashZero`)!
                    let p = (60_000.0 - (i as f64) * 450.0).max(12_000.0);
                    let vol = 2_000_000.0 + ((i % 9) as f64) * 350_000.0;
                    OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        p + 300.0,
                        p + 450.0,
                        p - 250.0,
                        p,
                        vol,
                    )
                })
                .collect();
            store
                .upsert_bars(
                    &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                    &bars,
                    "seed",
                    Some(true),
                )
                .unwrap();
        }

        // 1. Call `sumi_pretrade_mistake_guard` WITHOUT `nine_ball_ceiling` -> must auto-detect `0/3` (`M01` `HARD_VETO`)!
        let guard_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":405,"method":"tools/call","params":{"name":"sumi_pretrade_mistake_guard","arguments":{"symbol":"HOSE:FPT","entry_price":20000,"quantity":500,"as_of":"2025-12-31"}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let guard_resp: Value = serde_json::from_str(&guard_raw).unwrap();
        let guard_json: Value =
            serde_json::from_str(guard_resp["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(guard_json["severity"], "HARD_VETO");
        assert_eq!(guard_json["nineBallMaxHoldings"], 0);
        assert!(
            guard_json["triggeredWarnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w["shortCode"] == "M01"),
            "Expected M01 warning from live 0/3 ceiling, got: {guard_json}"
        );

        // 2. Call `sumi_routine_and_checklist` WITHOUT `nine_ball_ceiling` during intraday 10:30 ICT -> must wake Calm Mode (`suppressNonUrgentAlerts == false` or `nineBallCeilingCode == "0/3"`)!
        let routine_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":406,"method":"tools/call","params":{"name":"sumi_routine_and_checklist","arguments":{"action":"status","now_utc_ms":1756265400000}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let routine_resp: Value = serde_json::from_str(&routine_raw).unwrap();
        let routine_json: Value = serde_json::from_str(
            routine_resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(routine_json["nineBallCeilingCode"], "0/3");
    }
}
