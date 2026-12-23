//! JSON-RPC 2.0 stdio MCP Server (`sumi-mcp`, `protocolVersion = "2025-03-26"`).
//!
//! Exposes 24 quantitative & personal coaching tools (`5` `v3.1.0` `KT01` workstation tools preserved
//! 100% intact + `15` `< 6 KB` `Sumi Agent` Unified QMV × Medio × Nukida × PIT-BCTC tools + `4` `< 6 KB`
//! Personal Trading Coach tools) to `agy acp`, Yumeko agents, Claude, and Codex.

use std::io::{self, BufRead, Write};
use std::path::Path;

use serde_json::{Value, json};

use crate::agent_tools::{MAX_AGENT_MCP_BYTES, dispatch_agent_mcp_tool, is_mcp_readonly_mode};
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
            } else if is_mcp_readonly_mode() {
                let all = mcp_tool_definitions();
                let filtered: Vec<Value> = all
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|t| {
                        let name = t.get("name").and_then(Value::as_str).unwrap_or("");
                        sumi_agent_acp::PermissionPolicy::SUMI_CHAT_READONLY_MCP_TOOLS
                            .contains(&name)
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
                    let text_out = encode_valid_bounded_mcp_json(&payload, MAX_AGENT_MCP_BYTES);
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
            "description": "Xuất gói bằng chứng kỹ thuật KT01GateVerdictV1 + TechnicalEvidenceBundleV1 (.json + .md có ký SHA-256, advisory_only = true) sang kho Sumi (kt01_verdicts, đồng bộ một chiều sang Doraemi).",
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
            "description": "Lập kế hoạch lệnh thích ứng sàn (Cơ sở T+2 với SUMI_V4: 1 Full Slot 12.5% NAV, cổng R:R ≥ 1.2 neo Flip-Zone/VP60; playbook khác giữ chia lô 1/3 lô 100, R:R > 1.0, hoặc VN30F1M/Crypto T+0 1% NAV) kèm Action Chip vẽ lên biểu đồ.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbol": { "type": "string" },
                    "strategy_id": { "type": "string", "default": "SUMI_V4" },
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
                    "playbook": { "type": "string", "default": "SUMI_V4" },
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
                    "playbook": { "type": "string", "default": "SUMI_V4" },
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
                    "agent_playbook": { "type": "string", "default": "SUMI_V4" },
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
            "description": "Tìm kiếm toàn văn SQLite FTS5 unicode61 trên kho Toàn thư QMV + Medio + Nukida, bài giảng F1 (`module='guide'`), và lịch sử phiên/luận điểm PIT (`module='session'`, `<= as_of`, <=4KB).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "module": { "type": "string", "description": "Optional filter: 'guide', 'session' (PIT past chat/decisions <= as_of), 'constitution', 'profile', 'qmv_core', etc." },
                    "as_of": { "type": "string", "description": "Optional YYYY-MM-DD PIT cutoff enforced when module='session'." },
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
            "description": "Truy vấn BCTC Quý Point-in-Time nhân quả (IAS-33 EPS/ROE YoY, Thông tư 96/2020 +45d/+60d/+90d), cổng U6 chống pha loãng giấy & Tờ Lệnh Sáng T+1 (armedNextSessionOrders) của SUMI_V4 — bị khóa tuyệt đối khi SUMI_BLIND_LOCK=1 (<6KB).",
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
                    "account_equity_vnd": { "type": "number", "description": "Optional custom NAV equity denominator from Trade Planner (VND)" },
                    "max_position_pct": { "type": "number", "description": "Optional custom max single-symbol allocation (% NAV, default 20%)" },
                    "price_plane": { "type": "string", "enum": ["raw", "splits"], "description": "Price plane of supplied entry/sl/tp (`splits` chart vs `raw` VND)" },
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

/// Guarantees every MCP tool response (`24/24` tools) serializes to **100% valid JSON**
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

fn fits_mcp_wire_and_inner_budget(text: &str, max_inner_bytes: usize) -> bool {
    const JSONRPC_ENVELOPE_HEADROOM_BYTES: usize = 128;
    const MAX_JSONRPC_WIRE_BYTES: usize = 6_144;
    text.len() <= max_inner_bytes
        && serde_json::to_string(text).is_ok_and(|escaped| {
            escaped.len() + JSONRPC_ENVELOPE_HEADROOM_BYTES <= MAX_JSONRPC_WIRE_BYTES
        })
}

fn encode_valid_bounded_mcp_json(payload: &Value, max_bytes: usize) -> String {
    let initial = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_owned());
    if fits_mcp_wire_and_inner_budget(&initial, max_bytes) {
        return initial;
    }
    let mut working = payload.clone();
    for (arr_cap, str_cap) in [(16, 2400), (10, 1200), (6, 600), (3, 240), (1, 120)] {
        shrink_json_value_step(&mut working, arr_cap, str_cap);
        let candidate = serde_json::to_string(&working).unwrap_or_else(|_| "{}".to_owned());
        if fits_mcp_wire_and_inner_budget(&candidate, max_bytes) {
            return candidate;
        }
    }
    let fallback = json!({
        "truncatedForMcpBudget": true,
        "advisoryOnly": true,
        "note": "Payload exceeded 6KB MCP budget and was compacted safely."
    });
    fallback.to_string()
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
            let mut verdict_val = compact_kt01_verdict_value(
                serde_json::to_value(&out.verdict).map_err(|e| e.to_string())?,
            );
            let td = &out.topdown_context;
            let mut out_val = json!({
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
            });
            // Deduplicate identical `qmvBlackboxSnapshot` when `topdownSummary.qmvBlackbox` is already present
            // and the combined payload would exceed the 6,144 B JSON-RPC wire ceiling (`HOSE:FPT`, `HOSE:MBB`).
            if td.hp01_blackbox.is_some()
                && serde_json::to_string(&out_val)
                    .map(|s| !fits_mcp_wire_and_inner_budget(&s, MAX_AGENT_MCP_BYTES))
                    .unwrap_or(false)
                && let Some(v_obj) = verdict_val.as_object_mut()
            {
                v_obj.remove("qmvBlackboxSnapshot");
                out_val["verdict"] = verdict_val;
            }
            Ok(out_val)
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
            if is_mcp_readonly_mode() {
                let out = analyze_kt01_headless(ticker, as_of, market_db_override, None)?;
                let verdict_val = compact_kt01_verdict_value(
                    serde_json::to_value(&out.verdict).map_err(|e| e.to_string())?,
                );
                return Ok(json!({
                    "advisoryOnly": true,
                    "persisted": false,
                    "readonlyBlocked": true,
                    "note": "SUMI_MCP_READONLY=1 đang bật: tính kết luận KT01 trong RAM và bỏ qua ghi tệp lên đĩa (0-byte write).",
                    "verdict": verdict_val
                }));
            }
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
        assert!(
            call_resp["result"].get("structuredContent").is_none(),
            "tools/call must not duplicate structuredContent on the wire"
        );
        let call_payload: Value = serde_json::from_str(
            call_resp["result"]["content"][0]["text"]
                .as_str()
                .expect("content[0].text"),
        )
        .unwrap();
        assert_eq!(call_payload["verdict"]["advisoryOnly"], true);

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

    fn snapshot_dir_files_sha256(
        root: &std::path::Path,
    ) -> std::collections::BTreeMap<String, (u64, String)> {
        use sha2::{Digest, Sha256};

        fn walk(
            base: &std::path::Path,
            dir: &std::path::Path,
            out: &mut std::collections::BTreeMap<String, (u64, String)>,
        ) {
            let Ok(rd) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    walk(base, &p, out);
                } else if p.is_file() {
                    let bytes = std::fs::read(&p).unwrap_or_default();
                    let mut hasher = Sha256::new();
                    hasher.update(&bytes);
                    let digest = hex::encode(hasher.finalize());
                    let rel = p
                        .strip_prefix(base)
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.insert(rel, (bytes.len() as u64, digest));
                }
            }
        }

        let mut map = std::collections::BTreeMap::new();
        walk(root, root, &mut map);
        map
    }

    #[test]
    fn b6_readonly_mcp_enforces_zero_byte_disk_mutation_across_all_24_tools_on_v331_and_empty_db() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("sumi_b6_market.db");
        {
            let store = SqliteMarketStore::open(&db_path).unwrap();
            let base_ms = NaiveDate::from_ymd_opt(2025, 1, 1)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp_millis();
            for (ex, tk, base_px) in [
                ("HOSE", "FPT", 110_000.0),
                ("HOSE", "VNINDEX", 1_250.0),
                ("HNX", "VN30F1!", 1_310.0),
            ] {
                let sym = SymbolKey::new(ex, tk).unwrap();
                store
                    .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                        ex,
                        tk,
                        tk == "VNINDEX",
                    ))
                    .unwrap();
                let bars: Vec<OhlcvBar> = (0..200_i64)
                    .map(|i| {
                        let wave = ((i as f64) * 0.23).sin() * (base_px * 0.015);
                        let p = base_px + (i as f64) * (base_px * 0.0012) + wave;
                        OhlcvBar::new(
                            base_ms + i * 86_400_000,
                            p * 0.996,
                            p * 1.008,
                            p * 0.992,
                            p,
                            1_600_000.0,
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
        }
        // Keep authentic `PRAGMA journal_mode = WAL;` header and cleanly checkpoint + close so
        // `-wal`/`-shm` disappear on close (exact post-`Sumi.app` shutdown state for `[N1]`).
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_checkpoint(TRUNCATE);")
                .unwrap();
        }
        assert!(
            !std::path::PathBuf::from(format!("{}-wal", db_path.display())).exists(),
            "Cleanly closed WAL market DB must have no -wal sidecar before RO test"
        );

        // Create an authentic `v3.3.1`-schema `sumi_agent_memory.sqlite` in `WAL` mode WITHOUT any of the 8 `v3.4.0` tables!
        let v331_data_dir = tmp.path().join("v331_data");
        let v331_brain_dir = v331_data_dir.join("agent_brain");
        std::fs::create_dir_all(&v331_brain_dir).unwrap();
        let v331_mem_db = v331_brain_dir.join("sumi_agent_memory.sqlite");
        {
            let conn = rusqlite::Connection::open(&v331_mem_db).unwrap();
            conn.execute_batch(
                r#"
                PRAGMA journal_mode = WAL;
                CREATE TABLE knowledge_chunks (
                    chunk_id       TEXT PRIMARY KEY,
                    doc_path       TEXT NOT NULL,
                    module_tag     TEXT NOT NULL,
                    heading        TEXT NOT NULL,
                    content        TEXT NOT NULL,
                    content_sha256 TEXT NOT NULL
                );
                CREATE VIRTUAL TABLE knowledge_chunks_fts USING fts5(
                    chunk_id UNINDEXED,
                    module_tag,
                    heading,
                    content,
                    tokenize = 'unicode61 remove_diacritics 2'
                );
                INSERT INTO knowledge_chunks VALUES (
                    'agent_pack/CONSTITUTION.md#000',
                    'agent_pack/CONSTITUTION.md',
                    'constitution',
                    'Hiến Pháp',
                    'Kỷ luật 9 Quả Bóng và Keylevel Medio',
                    'sha_v331_seed'
                );
                INSERT INTO knowledge_chunks_fts VALUES (
                    'agent_pack/CONSTITUTION.md#000',
                    'constitution',
                    'Hiến Pháp',
                    'Kỷ luật 9 Quả Bóng và Keylevel Medio'
                );
                CREATE TABLE agent_decisions (
                    decision_id    TEXT PRIMARY KEY,
                    actor          TEXT NOT NULL,
                    symbol         TEXT NOT NULL,
                    interval       TEXT NOT NULL,
                    decision_date  TEXT NOT NULL,
                    strategy_id    TEXT NOT NULL,
                    stance         TEXT NOT NULL,
                    entry_price    REAL,
                    stop_loss      REAL,
                    target_price   REAL,
                    thesis_summary TEXT NOT NULL,
                    fox_advocate   TEXT NOT NULL,
                    created_at_ms  INTEGER NOT NULL
                );
                INSERT INTO agent_decisions VALUES (
                    'dec_v331_1', 'sumi_agent', 'HOSE:FPT', '1D', '2025-05-10', 'S10', 'BUY',
                    120000.0, 114000.0, 136000.0, 'Tam Hợp 123BO', 'Giữ SL Keylevel', 1746835200000
                );
                CREATE TABLE agent_settled_outcomes (
                    outcome_id       TEXT PRIMARY KEY,
                    decision_id      TEXT NOT NULL,
                    horizon_tag      TEXT NOT NULL,
                    resolved_date    TEXT NOT NULL,
                    realized_r       REAL NOT NULL,
                    max_favorable_r  REAL NOT NULL,
                    max_adverse_r    REAL NOT NULL,
                    discipline_score REAL NOT NULL,
                    outcome_note     TEXT NOT NULL
                );
                CREATE TABLE agent_lessons (
                    lesson_id       TEXT PRIMARY KEY,
                    decision_id     TEXT,
                    symbol          TEXT,
                    pattern_tag     TEXT NOT NULL,
                    created_date    TEXT NOT NULL,
                    resolved_date   TEXT NOT NULL,
                    lesson_markdown TEXT NOT NULL,
                    status          TEXT NOT NULL
                );
                CREATE TABLE wfo_validation_runs (
                    wfo_run_id        TEXT PRIMARY KEY,
                    hypothesis_title  TEXT NOT NULL,
                    playbook_id       TEXT NOT NULL,
                    sample_trades     INTEGER NOT NULL,
                    folds             INTEGER NOT NULL,
                    wfe_pct           REAL NOT NULL,
                    oos_profit_factor REAL NOT NULL,
                    oos_max_dd_pct    REAL NOT NULL,
                    constitution_ok   INTEGER NOT NULL,
                    passed_gate       INTEGER NOT NULL,
                    evidence_json     TEXT NOT NULL,
                    created_at_ms     INTEGER NOT NULL
                );
                CREATE TABLE skill_evolution_proposals (
                    proposal_id     TEXT PRIMARY KEY,
                    skill_name      TEXT NOT NULL,
                    wfo_run_id      TEXT NOT NULL,
                    patch_markdown  TEXT NOT NULL,
                    patch_sha256    TEXT NOT NULL,
                    prev_sha256     TEXT,
                    status          TEXT NOT NULL,
                    created_at_ms   INTEGER NOT NULL,
                    reviewed_at_ms  INTEGER
                );
                CREATE TABLE forward_shadow_scorecard (
                    entry_id              TEXT PRIMARY KEY,
                    seal_mode             TEXT NOT NULL,
                    seal_date             TEXT NOT NULL,
                    sealed_at_ms          INTEGER NOT NULL,
                    ticker                TEXT NOT NULL,
                    money_tier            TEXT NOT NULL,
                    source_actor          TEXT NOT NULL,
                    strategy_id           TEXT NOT NULL,
                    verdict_kind          TEXT NOT NULL,
                    order_type            TEXT NOT NULL,
                    nine_ball_ceiling     TEXT NOT NULL,
                    guard_change_alert    INTEGER NOT NULL,
                    vnindex_matched_date  INTEGER NOT NULL,
                    blackbox_provenance   TEXT NOT NULL,
                    blackbox_stars        INTEGER NOT NULL,
                    signal_close_price    REAL NOT NULL,
                    planned_entry_price   REAL,
                    stop_loss_price       REAL,
                    target_tp1_price      REAL,
                    dojo_discipline_score REAL NOT NULL,
                    payload_sha256        TEXT NOT NULL,
                    fill_status           TEXT NOT NULL DEFAULT 'PENDING',
                    filled_date           TEXT,
                    filled_price          REAL,
                    ret_t3_net_pct        REAL,
                    ret_t10_net_pct       REAL,
                    ret_t20_net_pct       REAL,
                    realized_r_t20        REAL,
                    mfe_20d_pct           REAL,
                    mae_20d_pct           REAL,
                    veto_saved_loss       INTEGER NOT NULL DEFAULT 0,
                    status_stage          TEXT NOT NULL DEFAULT 'OPEN_PENDING',
                    last_graded_bar_date  TEXT
                );
                PRAGMA wal_checkpoint(TRUNCATE);
                "#,
            )
            .unwrap();
        }
        assert!(
            !std::path::PathBuf::from(format!("{}-wal", v331_mem_db.display())).exists(),
            "Cleanly closed WAL memory DB must have no -wal sidecar before RO test"
        );

        // Also seed a cleanly closed `WAL`-mode `sumi_workspace.db` to exercise `agent_tools.rs` RO reader (`[N1]`).
        let v331_ws_db = v331_data_dir.join("sumi_workspace.db");
        {
            let ws_conn = rusqlite::Connection::open(&v331_ws_db).unwrap();
            ws_conn
                .execute_batch(
                    "PRAGMA journal_mode = WAL;
                     CREATE TABLE kv_store (key TEXT PRIMARY KEY, value_json TEXT NOT NULL);
                     CREATE TABLE nukida_journal_audits (
                         trade_id INTEGER NOT NULL,
                         ticker TEXT NOT NULL,
                         is_rule_violation_quarantined INTEGER NOT NULL DEFAULT 0,
                         PRIMARY KEY (ticker, trade_id)
                     );
                     PRAGMA wal_checkpoint(TRUNCATE);",
                )
                .unwrap();
        }
        assert!(
            !std::path::PathBuf::from(format!("{}-wal", v331_ws_db.display())).exists(),
            "Cleanly closed WAL workspace DB must have no -wal sidecar before RO test"
        );

        let all_24_calls: Vec<(&str, Value)> = vec![
            ("sumi_kt01_analyze_symbol", json!({"ticker": "HOSE:FPT"})),
            ("sumi_mtf_screen", json!({"scope": "HOSE", "limit": 5})),
            (
                "sumi_run_backtest",
                json!({"ticker": "HOSE:FPT", "preset": "qmv_s1"}),
            ),
            ("sumi_market_breadth_rrg", json!({})),
            (
                "sumi_export_kt01_verdict",
                json!({"ticker": "HOSE:FPT", "copy_to_yumeko_dropzone": true}),
            ),
            ("sumi_market_topdown_radar", json!({})),
            (
                "sumi_symbol_6step_diagnosis",
                json!({"symbol": "HOSE:FPT", "interval": "1D"}),
            ),
            ("sumi_symbol_fox_dna", json!({"symbol": "HOSE:FPT"})),
            ("sumi_screener_scan", json!({"limit": 5})),
            (
                "sumi_strategy_fit_ranker",
                json!({"symbol": "HOSE:FPT", "lookback_bars": 300}),
            ),
            (
                "sumi_propose_trade_plan_overlay",
                json!({"symbol": "HOSE:FPT", "strategy_id": "S10"}),
            ),
            (
                "sumi_backtest_run",
                json!({"symbol": "HOSE:FPT", "playbook": "S10"}),
            ),
            (
                "sumi_wfo_and_ablation",
                json!({"symbol": "HOSE:FPT", "playbook": "S10", "folds": 5, "persist_run": true}),
            ),
            (
                "sumi_compare_with_user",
                json!({"symbol": "HOSE:FPT", "user_playbook": "S4", "agent_playbook": "S10"}),
            ),
            (
                "sumi_dojo_step_session",
                json!({"symbol": "HOSE:FPT", "autonomous_scenarios": 1}),
            ),
            (
                "sumi_knowledge_search",
                json!({"query": "9 Quả Bóng", "module": "guide"}),
            ),
            (
                "sumi_skill_view",
                json!({"skill_name": "sumi-app-onboarding-mentor"}),
            ),
            (
                "sumi_memory_recall_and_record",
                json!({"action": "recall", "symbol": "HOSE:FPT"}),
            ),
            (
                "sumi_skill_propose_evolution",
                json!({"skill_name": "test-ro", "wfo_run_id": "wfo_1", "patch_markdown": "# Test"}),
            ),
            (
                "sumi_pit_bctc_and_armed_orders",
                json!({"symbol": "HOSE:FPT", "max_orders": 3}),
            ),
            ("sumi_user_real_portfolio", json!({"as_of": "2025-12-31"})),
            (
                "sumi_user_trade_history_forensics",
                json!({"as_of": "2025-12-31"}),
            ),
            (
                "sumi_pretrade_mistake_guard",
                json!({"symbol": "HOSE:FPT", "entry_price": 125000.0, "quantity": 500.0}),
            ),
            (
                "sumi_routine_and_checklist",
                json!({"action": "status", "now_utc_ms": 1756265400000_i64}),
            ),
        ];
        assert_eq!(all_24_calls.len(), 24);

        // Snapshot exact file count, byte sizes, and SHA-256 digests BEFORE calling all 24 tools
        let snap_before_v331 = snapshot_dir_files_sha256(tmp.path());

        crate::agent_tools::with_test_mcp_readonly_mode(true, || {
            let list_raw = handle_jsonrpc_line(
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#,
                Some(&db_path),
                Some(&v331_data_dir),
            )
            .unwrap();
            let list_val: Value = serde_json::from_str(&list_raw).unwrap();
            let ro_tools = list_val["result"]["tools"].as_array().unwrap();
            assert_eq!(
                ro_tools.len(),
                18,
                "SUMI_MCP_READONLY=1 tools/list must expose the exact 18 read-only tools"
            );
            for t in ro_tools {
                let tname = t["name"].as_str().unwrap_or("");
                assert!(
                    sumi_agent_acp::PermissionPolicy::SUMI_CHAT_READONLY_MCP_TOOLS.contains(&tname),
                    "Unexpected tool `{tname}` in SUMI_MCP_READONLY=1 tools/list"
                );
            }

            for (idx, (tool_name, args)) in all_24_calls.iter().enumerate() {
                let req = json!({
                    "jsonrpc": "2.0",
                    "id": 500 + idx,
                    "method": "tools/call",
                    "params": { "name": tool_name, "arguments": args }
                });
                let raw =
                    handle_jsonrpc_line(&req.to_string(), Some(&db_path), Some(&v331_data_dir))
                        .unwrap();
                let resp: Value = serde_json::from_str(&raw).unwrap();
                assert_eq!(
                    resp["result"]["isError"], false,
                    "Read-only v3.3.1 DB MCP call `{tool_name}` failed: {resp}"
                );
                let txt = resp["result"]["content"][0]["text"].as_str().unwrap();
                assert!(
                    txt.len() <= MAX_AGENT_MCP_BYTES,
                    "Tool `{tool_name}` exceeded 6KB budget: {}",
                    txt.len()
                );
                let payload: Value = serde_json::from_str(txt).unwrap();
                if *tool_name == "sumi_knowledge_search" {
                    assert!(
                        payload["hitCount"].as_u64().unwrap_or(0) > 0,
                        "sumi_knowledge_search on v3.3.1 DB must supplement missing v3.4 guide hits from embedded RAM: {payload}"
                    );
                }
                if *tool_name == "sumi_memory_recall_and_record" {
                    assert_eq!(
                        payload["decisions"].as_array().map(Vec::len),
                        Some(1),
                        "sumi_memory_recall_and_record must read seeded v3.3.1 agent_decisions row cleanly: {payload}"
                    );
                }
            }

            // Also verify mutating actions on `sumi_memory_recall_and_record` and `sumi_routine_and_checklist` polite-block with 0-byte write
            for (tool_name, args) in [
                (
                    "sumi_memory_recall_and_record",
                    json!({"action": "record_decision", "symbol": "HOSE:FPT"}),
                ),
                (
                    "sumi_routine_and_checklist",
                    json!({"action": "complete_step", "step": "step1"}),
                ),
                ("sumi_skill_view", json!({})),
            ] {
                let req = json!({
                    "jsonrpc": "2.0",
                    "id": 599,
                    "method": "tools/call",
                    "params": { "name": tool_name, "arguments": args }
                });
                let raw =
                    handle_jsonrpc_line(&req.to_string(), Some(&db_path), Some(&v331_data_dir))
                        .unwrap();
                let resp: Value = serde_json::from_str(&raw).unwrap();
                assert_eq!(resp["result"]["isError"], false);
            }
        });

        let snap_after_v331 = snapshot_dir_files_sha256(tmp.path());
        assert_eq!(
            snap_before_v331, snap_after_v331,
            "SUMI_MCP_READONLY=1 on WAL v3.3.1 DB (0755 dir) violated 0-byte disk invariant!"
        );

        // Scenario B: Completely non-existent `empty_data` directory (no SQLite DB at all)
        let empty_data_dir = tmp.path().join("empty_brand_new_data");
        crate::agent_tools::with_test_mcp_readonly_mode(true, || {
            for (idx, (tool_name, args)) in all_24_calls.iter().enumerate() {
                let req = json!({
                    "jsonrpc": "2.0",
                    "id": 700 + idx,
                    "method": "tools/call",
                    "params": { "name": tool_name, "arguments": args }
                });
                let raw =
                    handle_jsonrpc_line(&req.to_string(), Some(&db_path), Some(&empty_data_dir))
                        .unwrap();
                let resp: Value = serde_json::from_str(&raw).unwrap();
                assert_eq!(
                    resp["result"]["isError"], false,
                    "Read-only empty-dir MCP call `{tool_name}` failed: {resp}"
                );
            }
        });
        assert!(
            !empty_data_dir.exists(),
            "SUMI_MCP_READONLY=1 must not create `empty_brand_new_data` directory"
        );
        assert_eq!(
            snap_before_v331,
            snapshot_dir_files_sha256(tmp.path()),
            "SUMI_MCP_READONLY=1 on empty dir violated 0-byte disk invariant!"
        );

        // Scenario C (`[N1]`): Lock all directories `chmod 0555` on Unix and invoke all 24 MCP tools
        // against the real `WAL`-mode SQLite files — must succeed (`isError == false`) with 0-byte mutation!
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            struct ChmodRestoreGuard(Vec<std::path::PathBuf>);
            impl Drop for ChmodRestoreGuard {
                fn drop(&mut self) {
                    for dir in &self.0 {
                        let _ =
                            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755));
                    }
                }
            }
            let dirs_to_lock = vec![
                tmp.path().to_path_buf(),
                v331_data_dir.clone(),
                v331_brain_dir.clone(),
            ];
            let _restore = ChmodRestoreGuard(dirs_to_lock.clone());
            // Lock inner directories first, outer directory last
            for dir in dirs_to_lock.iter().rev() {
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
            }

            crate::agent_tools::with_test_mcp_readonly_mode(true, || {
                for (idx, (tool_name, args)) in all_24_calls.iter().enumerate() {
                    let req = json!({
                        "jsonrpc": "2.0",
                        "id": 900 + idx,
                        "method": "tools/call",
                        "params": { "name": tool_name, "arguments": args }
                    });
                    let raw =
                        handle_jsonrpc_line(&req.to_string(), Some(&db_path), Some(&v331_data_dir))
                            .unwrap();
                    let resp: Value = serde_json::from_str(&raw).unwrap();
                    assert_eq!(
                        resp["result"]["isError"], false,
                        "Read-only chmod 0555 WAL DB MCP call `{tool_name}` failed: {resp}"
                    );
                }
            });
        }
        assert_eq!(
            snap_before_v331,
            snapshot_dir_files_sha256(tmp.path()),
            "SUMI_MCP_READONLY=1 on chmod 0555 WAL DB violated 0-byte disk invariant!"
        );
    }

    #[test]
    fn b8_and_b9_pretrade_custom_equity_split_plane_and_arena_symbol_vs_portfolio_isolation() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("sumi_b8_b9_market.db");
        let data_dir = tmp.path().join("b8_b9_data");
        let store = SqliteMarketStore::open(&db_path).unwrap();

        let base_ms = NaiveDate::from_ymd_opt(2024, 9, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let split_ms = NaiveDate::from_ymd_opt(2025, 3, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();

        // Seed FPT, HPG (with 2:1 split at 2025-03-01: pre-split RAW=40,000, Splits=20,000), SSI, and VNINDEX
        for (tk, raw_pre, split_factor_pre) in [
            ("FPT", 120_000.0, 1.0),
            ("HPG", 40_000.0, 0.5),
            ("SSI", 30_000.0, 1.0),
            ("VNINDEX", 1_260.0, 1.0),
        ] {
            let sym = SymbolKey::new("HOSE", tk).unwrap();
            store
                .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                    "HOSE",
                    tk,
                    tk == "VNINDEX",
                ))
                .unwrap();
            let mut split_bars = Vec::new();
            let mut raw_bars = Vec::new();
            for i in 0..240_i64 {
                let ts = base_ms + i * 86_400_000;
                let k = if ts < split_ms { split_factor_pre } else { 1.0 };
                let raw_px = if ts < split_ms {
                    raw_pre + (i as f64) * 20.0
                } else {
                    raw_pre * split_factor_pre + (i as f64) * 10.0
                };
                let adj_px = raw_px * k;
                let vol = 1_500_000.0 + ((i * 37) % 11) as f64 * 280_000.0;
                raw_bars.push(OhlcvBar::new(
                    ts,
                    raw_px * 0.995,
                    raw_px * 1.01,
                    raw_px * 0.99,
                    raw_px,
                    vol,
                ));
                split_bars.push(OhlcvBar::new(
                    ts,
                    adj_px * 0.995,
                    adj_px * 1.01,
                    adj_px * 0.99,
                    adj_px,
                    vol / k,
                ));
            }
            store
                .upsert_bars(
                    &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                    &split_bars,
                    "seed",
                    Some(true),
                )
                .unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&sym, Interval::D1, Adjustment::Unadjusted),
                    &raw_bars,
                    "seed",
                    Some(true),
                )
                .unwrap();
        }

        // [B8.1 & B8.2]: Historical `as_of = 2025-01-15` on HPG (`k = 0.5`, Splits = 21,360, RAW = 42,720)
        // Passing `price_plane: "splits"`, `entry_price: 21360`, `stop_loss: 20400`, `quantity: 10000` (213.6M VND)
        // with custom `account_equity_vnd: 2_000_000_000` & `max_position_pct: 25.0`:
        // - Projected weight MUST be `213.6M / 2,000M = 10.68%` (NOT `42.72%` vs `500M` -> NO false `M09`!)
        // - `Splits` price MUST normalize cleanly to `RAW = 42,720` without `k^2` distortion!
        let b8_large_raw = handle_jsonrpc_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 801,
                "method": "tools/call",
                "params": {
                    "name": "sumi_pretrade_mistake_guard",
                    "arguments": {
                        "symbol": "HOSE:HPG",
                        "entry_price": 21_360.0,
                        "stop_loss": 20_400.0,
                        "target_price": 24_500.0,
                        "quantity": 10_000.0,
                        "account_equity_vnd": 2_000_000_000.0,
                        "max_position_pct": 25.0,
                        "price_plane": "splits",
                        "nine_ball_ceiling": "2/3",
                        "guard_change_alert": false,
                        "as_of": "2025-01-15"
                    }
                }
            })
            .to_string(),
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let b8_large_resp: Value = serde_json::from_str(&b8_large_raw).unwrap();
        assert_eq!(b8_large_resp["result"]["isError"], false);
        let b8_large: Value = serde_json::from_str(
            b8_large_resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        let proj_pct = b8_large["projectedSymbolWeightPct"].as_f64().unwrap();
        assert!(
            (proj_pct - 10.68).abs() < 0.25,
            "Expected projectedSymbolWeightPct ~10.68% on 2B NAV without k^2 distortion, got {b8_large}"
        );
        assert!(
            !b8_large["triggeredWarnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w["shortCode"] == "M09" || w["shortCode"] == "M02"),
            "Must not trigger false M09 (vs 500M) or false M02 (k^2 split distortion): {b8_large}"
        );

        // Also test custom small `account_equity_vnd = 200_000_000` (must NOT be clamped up to 500M!)
        let b8_small_raw = handle_jsonrpc_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 802,
                "method": "tools/call",
                "params": {
                    "name": "sumi_pretrade_mistake_guard",
                    "arguments": {
                        "symbol": "HOSE:FPT",
                        "entry_price": 122_000.0,
                        "stop_loss": 116_000.0,
                        "target_price": 135_000.0,
                        "quantity": 500.0,
                        "account_equity_vnd": 200_000_000.0,
                        "max_position_pct": 20.0,
                        "price_plane": "raw",
                        "nine_ball_ceiling": "2/3",
                        "guard_change_alert": false,
                        "as_of": "2025-01-15"
                    }
                }
            })
            .to_string(),
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let b8_small_resp: Value = serde_json::from_str(&b8_small_raw).unwrap();
        let b8_small: Value = serde_json::from_str(
            b8_small_resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert!(
            b8_small["triggeredWarnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w["shortCode"] == "M09"),
            "61M order on custom 200M equity (30.5% > 20%) must trigger M09: {b8_small}"
        );

        // [B9]: Seed real portfolio transactions ONLY on HPG (+30M profit) and SSI (-45M loss), 0 trades on FPT!
        use sumi_data::personal_gateway::{
            AdvisorProfileSyncDto, FullPersonalGatewayBundle, RealBrokerTransactionRecord,
            RealInstrumentKind, RealPortfolioWorkspaceSnapshotDto,
        };
        let mem_dir = sumi_agent_memory::default_agent_brain_dir(Some(&data_dir));
        let mem = sumi_agent_memory::SumiAgentMemoryStore::open(&mem_dir, None).unwrap();
        let sync_res = FullPersonalGatewayBundle {
            workspace: RealPortfolioWorkspaceSnapshotDto {
                workspace_revision: "rev_b9".to_owned(),
                as_of: "2025-04-01".to_owned(),
                nav_vnd: 500_000_000.0,
                cash_vnd: 500_000_000.0,
                market_value_vnd: 0.0,
                opening_date: Some("2024-01-01".to_owned()),
                opening_cash_vnd: Some(500_000_000.0),
                performance_start: Some("2024-01-02".to_owned()),
                period_start: Some("2024-01-01".to_owned()),
                opening_positions: Vec::new(),
                holdings: Vec::new(),
                annual_table: Vec::new(),
                contributions: Vec::new(),
                advisor_profile: AdvisorProfileSyncDto::default(),
                synced_at_ms: 1_750_000_000_000,
                borrowed_from_yumeko: false,
            },
            transactions: vec![
                RealBrokerTransactionRecord {
                    tx_uid: "tx_hpg_b".to_owned(),
                    upstream_id: Some(1),
                    trade_date: "2024-10-01".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 5_000.0,
                    price_vnd: 40_000.0,
                    gross_amount_vnd: 200_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_000,
                },
                RealBrokerTransactionRecord {
                    tx_uid: "tx_hpg_s".to_owned(),
                    upstream_id: Some(2),
                    trade_date: "2024-10-20".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 5_000.0,
                    price_vnd: 46_000.0,
                    gross_amount_vnd: 230_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_000,
                },
                RealBrokerTransactionRecord {
                    tx_uid: "tx_ssi_b".to_owned(),
                    upstream_id: Some(3),
                    trade_date: "2024-11-01".to_owned(),
                    symbol: "SSI".to_owned(),
                    canonical_ticker: "HOSE:SSI".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 10_000.0,
                    price_vnd: 30_000.0,
                    gross_amount_vnd: 300_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_000,
                },
                RealBrokerTransactionRecord {
                    tx_uid: "tx_ssi_s".to_owned(),
                    upstream_id: Some(4),
                    trade_date: "2024-11-25".to_owned(),
                    symbol: "SSI".to_owned(),
                    canonical_ticker: "HOSE:SSI".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 10_000.0,
                    price_vnd: 25_500.0,
                    gross_amount_vnd: 255_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_000,
                },
            ],
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        };
        mem.persist_personal_gateway_bundle(&sync_res).unwrap();

        // 1. Call `sumi_compare_with_user` on `HOSE:FPT` (0 real trades, 0 paper trades):
        //    MUST NOT plot HPG/SSI markers on FPT; MUST return real cumulative MaxDD ((530M - 485M)/530M = 8.49%)!
        let b9_no_sym_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":803,"method":"tools/call","params":{"name":"sumi_compare_with_user","arguments":{"symbol":"HOSE:FPT","as_of":"2025-04-01"}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let b9_no_sym_resp: Value = serde_json::from_str(&b9_no_sym_raw).unwrap();
        assert_eq!(b9_no_sym_resp["result"]["isError"], false);
        let b9_no_sym: Value = serde_json::from_str(
            b9_no_sym_resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            b9_no_sym["comparisonMode"],
            "portfolio_reference_no_symbol_trades"
        );
        assert_eq!(b9_no_sym["userTradesCountForSymbol"], 0);
        assert!(b9_no_sym["tradeMarkers"].as_array().unwrap().is_empty());
        assert!(b9_no_sym["humanMarkers"].as_array().unwrap().is_empty());
        let port_dd = b9_no_sym["human"]["maxDrawdownPct"].as_f64().unwrap();
        assert!(
            (port_dd - 8.49).abs() < 0.15,
            "Portfolio reference MaxDD must compute real cumulative drawdown ~8.49% (500M -> 530M -> 485M), got {b9_no_sym}"
        );
        assert!(
            b9_no_sym["coachingInsight"]
                .as_str()
                .unwrap_or("")
                .contains("HOSE:FPT")
        );

        // 2. Seed a `paper_broker:HOSE:FPT:1D` closed trade in `sumi_workspace.db` -> `B9(a)` must compare on FPT's paper trade!
        let fpt_candles = crate::agent_tools::load_causal_candles(
            Some(&store),
            &SymbolKey::new("HOSE", "FPT").unwrap(),
            "1D",
            Some("2025-04-01"),
            300,
        )
        .0;
        let mut cfg = sumi_core::trading::AccountConfig {
            initial_cash: 500_000_000.0,
            commission_bps: 15.0,
            tax_sell_bps: 10.0,
            venue: sumi_core::journal::ExchangeVenue::Hose,
            enforce_vn_t2_lot_lock: true,
            ..sumi_core::trading::AccountConfig::default()
        };
        cfg.sanitize();
        let mut sess = sumi_core::trading::TradingSession::new(cfg);
        sess.reset_at(&fpt_candles, 10);
        sess.submit_order(
            sumi_core::trading::OrderRequest {
                side: sumi_core::trading::OrderSide::Buy,
                kind: sumi_core::trading::OrderKind::Market,
                quantity: 500.0,
                stop_loss: Some(110_000.0),
                take_profit: None,
            },
            &fpt_candles,
            10,
        )
        .unwrap();
        sess.advance_through_bars(&fpt_candles, 11, 20);
        sess.flatten_position(&fpt_candles, 20).unwrap();
        sess.advance_through_bars(&fpt_candles, 21, 25);
        assert_eq!(sess.closed_trades().len(), 1);

        let ws_db_path = data_dir.join("sumi_workspace.db");
        {
            let ws_conn = rusqlite::Connection::open(&ws_db_path).unwrap();
            ws_conn
                .execute_batch(
                    "CREATE TABLE kv_store (key TEXT PRIMARY KEY, value_json TEXT NOT NULL);",
                )
                .unwrap();
            let snap_json = json!({
                "ticker": "HOSE:FPT",
                "interval": "1D",
                "config": cfg,
                "sessionStartBaseIndex": sess.session_start_base_index,
                "commands": sess.commands,
                "orderTypesMeta": {}
            })
            .to_string();
            ws_conn
                .execute(
                    "INSERT INTO kv_store (key, value_json) VALUES (?1, ?2)",
                    rusqlite::params!["paper_broker:HOSE:FPT:1D", snap_json],
                )
                .unwrap();
        }

        let b9_paper_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":804,"method":"tools/call","params":{"name":"sumi_compare_with_user","arguments":{"symbol":"HOSE:FPT","as_of":"2025-04-01"}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let b9_paper_resp: Value = serde_json::from_str(&b9_paper_raw).unwrap();
        assert_eq!(b9_paper_resp["result"]["isError"], false);
        let b9_paper: Value = serde_json::from_str(
            b9_paper_resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(b9_paper["comparisonMode"], "paper_broker_symbol_duel");
        assert_eq!(b9_paper["userTradesCountForSymbol"], 1);
        assert_eq!(b9_paper["tradeMarkers"].as_array().unwrap().len(), 1);
        assert_eq!(b9_paper["humanMarkers"].as_array().unwrap().len(), 1);
        assert!(
            b9_paper["tradeMarkers"][0]["entryPrice"].as_f64().unwrap() > 100_000.0,
            "Marker on HOSE:FPT must use FPT's true ~120k VND price coordinate, got {b9_paper}"
        );
    }

    #[test]
    fn v35_readonly_tools_list_18_parity_and_antigravity_cli_schema_budget() {
        let op_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#,
            None,
            None,
        )
        .unwrap();
        let op_val: Value = serde_json::from_str(&op_raw).unwrap();
        assert_eq!(
            op_val["result"]["tools"].as_array().unwrap().len(),
            24,
            "Default operator tools/list must expose all 24 tools"
        );

        crate::agent_tools::with_test_mcp_readonly_mode(true, || {
            let ro_raw = handle_jsonrpc_line(
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
                None,
                None,
            )
            .unwrap();
            let ro_val: Value = serde_json::from_str(&ro_raw).unwrap();
            let tools = ro_val["result"]["tools"].as_array().unwrap();
            assert_eq!(tools.len(), 18);
            let mut actual: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
            actual.sort_unstable();
            let mut expected =
                sumi_agent_acp::PermissionPolicy::SUMI_CHAT_READONLY_MCP_TOOLS.to_vec();
            expected.sort_unstable();
            assert_eq!(actual, expected);

            let ro_schema_bytes = serde_json::to_string(tools).unwrap().len();
            assert!(
                ro_schema_bytes < 25_000,
                "Sumi 18-tool readonly schema ({ro_schema_bytes} bytes) must stay well under 25 KB so combined Yumeko+Sumi stays < 45,000 bytes"
            );
        });
    }

    #[test]
    fn v42_mcp_unification_sumi_v4_signature_gearbox_screener_and_s11_t0_isolation() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("sumi_v42_mcp.db");
        let data_dir = tmp.path().join("v42_data");
        let store = SqliteMarketStore::open(&db_path).unwrap();

        let base_ms = NaiveDate::from_ymd_opt(2025, 1, 2)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();

        for (ex, tk, base_px) in [
            ("HOSE", "FPT", 120_000.0),
            ("HOSE", "SYNTH", 68_000.0),
            ("HOSE", "VNINDEX", 1_260.0),
            ("HNX", "VN30F1!", 1_325.0),
        ] {
            let sym = SymbolKey::new(ex, tk).unwrap();
            store
                .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                    ex,
                    tk,
                    tk == "VNINDEX",
                ))
                .unwrap();
            let bars: Vec<OhlcvBar> = (0..180_i64)
                .map(|i| {
                    let drift = (i as f64) * (base_px * 0.0018);
                    let wave = ((i as f64) * 0.28).sin() * (base_px * 0.012);
                    let p = base_px + drift + wave;
                    let vol = 2_200_000.0 + ((i % 7) as f64) * 350_000.0;
                    OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        p * 0.996,
                        p * 1.012,
                        p * 0.991,
                        p,
                        vol,
                    )
                })
                .collect();
            for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
                store
                    .upsert_bars(
                        &SeriesKey::new(&sym, Interval::D1, adj),
                        &bars,
                        "seed",
                        Some(true),
                    )
                    .unwrap();
            }
        }

        // 1a. Cash equity 1D `sumi_symbol_6step_diagnosis` on `HOSE:SYNTH` (standalone Native BB v4.1)
        let synth_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":909,"method":"tools/call","params":{"name":"sumi_symbol_6step_diagnosis","arguments":{"symbol":"HOSE:SYNTH","interval":"1D"}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let synth_resp: Value = serde_json::from_str(&synth_raw).unwrap();
        assert_eq!(synth_resp["result"]["isError"], false);
        let synth_json: Value =
            serde_json::from_str(synth_resp["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(synth_json["blackboxProvenance"], "sumi_native_bb_v41");
        assert_eq!(
            synth_json["sumiV4Signature"]["bbProvenance"],
            "sumi_native_bb_v41"
        );

        // 1b. Cash equity 1D `sumi_symbol_6step_diagnosis` on `HOSE:FPT` -> `qmv_real` (if Yumeko DB present) or `sumi_native_bb_v41`
        let diag_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":910,"method":"tools/call","params":{"name":"sumi_symbol_6step_diagnosis","arguments":{"symbol":"HOSE:FPT","interval":"1D"}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let diag_resp: Value = serde_json::from_str(&diag_raw).unwrap();
        assert_eq!(diag_resp["result"]["isError"], false);
        let diag_txt = diag_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(diag_txt.len() <= MAX_AGENT_MCP_BYTES);
        let diag_json: Value = serde_json::from_str(diag_txt).unwrap();
        let prov = diag_json["blackboxProvenance"].as_str().unwrap();
        assert!(
            matches!(prov, "qmv_real" | "sumi_native_bb_v41"),
            "Unexpected provenance `{prov}`: {diag_json}"
        );
        assert!(
            diag_json["sumiV4Signature"].is_object(),
            "Expected sumiV4Signature object on cash equity 1D: {diag_json}"
        );
        assert_eq!(diag_json["sumiV4Signature"]["bbProvenance"], prov);
        assert_ne!(
            diag_json["recommendedSetup"]["playbook"], "S10",
            "Cash equity 1D must never fall back to legacy S10: {diag_json}"
        );

        // 2. Blind alias `sumi_symbol_6step_diagnosis` -> `blind_100` & `rs20Pct == null`
        let blind_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":911,"method":"tools/call","params":{"name":"sumi_symbol_6step_diagnosis","arguments":{"symbol":"HOSE:FPT","interval":"1D","blind_alias":"MÃ ẨN #07"}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let blind_resp: Value = serde_json::from_str(&blind_raw).unwrap();
        let blind_json: Value =
            serde_json::from_str(blind_resp["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(blind_json["symbol"], "MÃ ẨN #07");
        assert_eq!(blind_json["blackboxProvenance"], "blind_normalized");
        assert_eq!(blind_json["sumiV4Signature"]["pricePlane"], "blind_100");
        assert_eq!(
            blind_json["sumiV4Signature"]["bbProvenance"],
            "blind_normalized"
        );
        assert_eq!(
            blind_json["sumiV4Signature"]["rs20VsVnindexPct"]
                .as_f64()
                .unwrap(),
            0.0
        );

        // 3. Derivatives `HNX:VN30F1!` -> keeps `S11` & `sumiV4Signature == null`
        let deriv_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":912,"method":"tools/call","params":{"name":"sumi_symbol_6step_diagnosis","arguments":{"symbol":"HNX:VN30F1!","interval":"1D"}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let deriv_resp: Value = serde_json::from_str(&deriv_raw).unwrap();
        let deriv_json: Value =
            serde_json::from_str(deriv_resp["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(deriv_json["recommendedSetup"]["playbook"], "S11");
        assert!(deriv_json["sumiV4Signature"].is_null());

        // 4. `sumi_market_topdown_radar` -> `marketSlotGearbox`
        let radar_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":913,"method":"tools/call","params":{"name":"sumi_market_topdown_radar","arguments":{}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let radar_resp: Value = serde_json::from_str(&radar_raw).unwrap();
        let radar_txt = radar_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(radar_txt.len() <= MAX_AGENT_MCP_BYTES);
        let radar_json: Value = serde_json::from_str(radar_txt).unwrap();
        let slots = radar_json["marketSlotGearbox"]["maxSlots"]
            .as_u64()
            .unwrap();
        assert!([0, 2, 4, 6].contains(&slots));

        // 5. `sumi_screener_scan` honors `preset_or_rules` (canonical catalog ID, legacy `_pass` alias & short preset)
        for rule_arg in [
            "sumi_v4.tier1_flow_gate",
            "sumi_v4.tier1_flow_gate_pass",
            "sumi_v4.m2_breakout_2_3_lvn",
        ] {
            let req = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 914,
                "method": "tools/call",
                "params": {
                    "name": "sumi_screener_scan",
                    "arguments": { "preset_or_rules": rule_arg, "limit": 5 }
                }
            });
            let scan_raw =
                handle_jsonrpc_line(&req.to_string(), Some(&db_path), Some(&data_dir)).unwrap();
            let scan_resp: Value = serde_json::from_str(&scan_raw).unwrap();
            assert_eq!(scan_resp["result"]["isError"], false);
            let scan_txt = scan_resp["result"]["content"][0]["text"].as_str().unwrap();
            assert!(scan_txt.len() <= MAX_AGENT_MCP_BYTES);
            let scan_json: Value = serde_json::from_str(scan_txt).unwrap();
            assert_eq!(scan_json["presetOrRules"], rule_arg);
        }

        // 6. `sumi_backtest_run` & `sumi_propose_trade_plan_overlay` default to `SUMI_V4` on cash equity, `S11` on `VN30F1!`
        let bt_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":915,"method":"tools/call","params":{"name":"sumi_backtest_run","arguments":{"symbol":"HOSE:FPT"}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let bt_json: Value = serde_json::from_str(
            serde_json::from_str::<Value>(&bt_raw).unwrap()["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(bt_json["playbook"], "SUMI_V4");

        let plan_fpt_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":916,"method":"tools/call","params":{"name":"sumi_propose_trade_plan_overlay","arguments":{"symbol":"HOSE:FPT"}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let plan_fpt_json: Value = serde_json::from_str(
            serde_json::from_str::<Value>(&plan_fpt_raw).unwrap()["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(plan_fpt_json["actionChip"]["playbookId"], "SUMI_V4");

        let plan_f1_raw = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":917,"method":"tools/call","params":{"name":"sumi_propose_trade_plan_overlay","arguments":{"symbol":"HNX:VN30F1!"}}}"#,
            Some(&db_path),
            Some(&data_dir),
        )
        .unwrap();
        let plan_f1_json: Value = serde_json::from_str(
            serde_json::from_str::<Value>(&plan_f1_raw).unwrap()["result"]["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(plan_f1_json["actionChip"]["playbookId"], "S11");
    }

    #[test]
    fn v43_upg4_mcp_screener_and_pit_bctc_live_valuation_respect_6144_envelope_budget() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("sumi_v43_upg4.db");
        let data_dir = tmp.path().join("v43_data");
        let store = SqliteMarketStore::open(&db_path).unwrap();

        let base_ms = NaiveDate::from_ymd_opt(2025, 1, 2)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();

        let vni_sym = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        store
            .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                "HOSE", "VNINDEX", true,
            ))
            .unwrap();
        let vni_bars: Vec<OhlcvBar> = (0..180_i64)
            .map(|i| {
                let p = 1_240.0 + (i as f64) * 0.9;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    p - 2.0,
                    p + 4.0,
                    p - 3.0,
                    p,
                    7.5e8,
                )
            })
            .collect();
        store
            .upsert_bars(
                &SeriesKey::new(&vni_sym, Interval::D1, Adjustment::Splits),
                &vni_bars,
                "tradingview",
                Some(true),
            )
            .unwrap();

        let tickers = [
            "FPT", "TCB", "VCB", "MBB", "ACB", "CTG", "BID", "SSI", "VND", "HPG", "MWG", "PNJ",
            "DGC", "CTR", "FRT", "GMD",
        ];
        let mut enriched_rows = Vec::new();
        for (idx, tk) in tickers.iter().enumerate() {
            let sk = SymbolKey::new("HOSE", tk).unwrap();
            store
                .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                    "HOSE", tk, false,
                ))
                .unwrap();

            // Simulate a 1.50x post-Q1 stock split on TCB; 1.0x on others
            let split_mult = if *tk == "TCB" { 1.50 } else { 1.0 };
            let mut splits_b = Vec::with_capacity(180);
            let mut unadj_b = Vec::with_capacity(180);
            for i in 0..180_i64 {
                let ts = base_ms + i * 86_400_000;
                let adj_px = 40_000.0 + (idx as f64) * 1_500.0 + (i as f64) * 180.0;
                let vol = 3_500_000.0 * (0.8 + ((i % 5) as f64) * 0.15);
                splits_b.push(OhlcvBar::new(
                    ts,
                    adj_px * 0.992,
                    adj_px * 1.012,
                    adj_px * 0.988,
                    adj_px,
                    vol * split_mult,
                ));
                let raw_px = if i < 110 { adj_px * split_mult } else { adj_px };
                let raw_vol = if i < 110 { vol } else { vol * split_mult };
                unadj_b.push(OhlcvBar::new(
                    ts,
                    raw_px * 0.992,
                    raw_px * 1.012,
                    raw_px * 0.988,
                    raw_px,
                    raw_vol,
                ));
            }
            store
                .upsert_bars(
                    &SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                    &splits_b,
                    "tradingview",
                    Some(true),
                )
                .unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&sk, Interval::D1, Adjustment::Unadjusted),
                    &unadj_b,
                    "tradingview",
                    Some(true),
                )
                .unwrap();

            for fq in 1..=4_u8 {
                let q_end = base_ms - ((5 - i64::from(fq)) * 45) * 86_400_000 + 20 * 86_400_000;
                enriched_rows.push(sumi_data::EnrichedPitQuarterRow {
                    exchange: "HOSE".to_owned(),
                    symbol: (*tk).to_owned(),
                    fiscal_year: if fq <= 3 { 2024 } else { 2025 },
                    fiscal_quarter: if fq <= 3 { fq + 1 } else { 1 },
                    fye_month: 12,
                    period_end_ms: q_end,
                    published_at_ms: Some(q_end + 30 * 86_400_000),
                    public_visible_ts_ms: q_end + 45 * 86_400_000,
                    equity_vnd: Some(25_000_000_000_000.0),
                    charter_capital_vnd: Some(10_000_000_000_000.0),
                    share_premium_vnd: Some(0.0),
                    npat_parent_vnd: Some(1_100_000_000_000.0),
                    npat_total_vnd: Some(1_250_000_000_000.0),
                    eps_ttm: Some(4_500.0),
                    eps_yoy_pct: Some(22.0),
                    roe_pct: Some(19.5),
                    net_profit_yoy_pct: Some(21.0),
                    dilution_pct: Some(0.0),
                    source: "vndirect_finfo_v4".to_owned(),
                });
            }
        }
        store
            .upsert_enriched_pit_quarterly_fundamentals(&enriched_rows, false, base_ms)
            .unwrap();

        // 1. `sumi_screener_scan` with `limit: 15` stays <= 6,144 B full JSON-RPC envelope & separates returnedCount vs totalMatchedCount
        let scan_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 931,
            "method": "tools/call",
            "params": {
                "name": "sumi_screener_scan",
                "arguments": { "preset_or_rules": "sumi_v4.tier1_flow_gate", "limit": 15, "ball_filter": "DT1,DT2,DT3" }
            }
        });
        let scan_raw =
            handle_jsonrpc_line(&scan_req.to_string(), Some(&db_path), Some(&data_dir)).unwrap();
        assert!(
            scan_raw.len() <= 6_144,
            "sumi_screener_scan JSON-RPC envelope must remain <= 6,144 B (got {})",
            scan_raw.len()
        );
        let scan_env: Value = serde_json::from_str(&scan_raw).unwrap();
        let scan_txt = scan_env["result"]["content"][0]["text"].as_str().unwrap();
        assert!(scan_txt.len() <= 5_100);
        let scan_body: Value = serde_json::from_str(scan_txt).unwrap();
        assert!(scan_body.get("truncatedForMcpBudget").is_none());
        let cands = scan_body["candidates"].as_array().unwrap();
        assert_eq!(
            scan_body["returnedCount"].as_u64(),
            Some(cands.len() as u64)
        );
        assert!(
            scan_body["totalMatchedCount"].as_u64().unwrap() >= cands.len() as u64,
            "totalMatchedCount must be >= returnedCount"
        );
        if let Some(first) = cands.first() {
            assert!(first["pe"].as_f64().unwrap() > 0.0);
            assert!(first["pb"].as_f64().unwrap() > 0.0);
            assert!(first["marketCapBn"].as_f64().unwrap() > 0.0);
        }

        // 2. `sumi_pit_bctc_and_armed_orders` includes split-adjusted `liveValuation`, keeps all 4 `recentQuarters`, and stays <= 6,144 B
        let bctc_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 932,
            "method": "tools/call",
            "params": {
                "name": "sumi_pit_bctc_and_armed_orders",
                "arguments": { "symbol": "HOSE:TCB", "max_orders": 6, "use_yumeko_qmv_real": false }
            }
        });
        let bctc_raw =
            handle_jsonrpc_line(&bctc_req.to_string(), Some(&db_path), Some(&data_dir)).unwrap();
        assert!(
            bctc_raw.len() <= 6_144,
            "sumi_pit_bctc_and_armed_orders JSON-RPC envelope must remain <= 6,144 B (got {})",
            bctc_raw.len()
        );
        let bctc_env: Value = serde_json::from_str(&bctc_raw).unwrap();
        let bctc_body: Value =
            serde_json::from_str(bctc_env["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(
            bctc_body["symbolPitBctc"]["recentQuarters"]
                .as_array()
                .unwrap()
                .len(),
            4,
            "All 4 recentQuarters must be preserved under the 3,600 B inner budget"
        );
        let lv = &bctc_body["symbolPitBctc"]["liveValuation"];
        assert!(
            (lv["postSplitFactor"].as_f64().unwrap() - 1.50).abs() < 1e-3,
            "TCB 1.50x post-Q1 split factor must be reflected in liveValuation, got {lv}"
        );
        assert!(lv["pe"].as_f64().unwrap() > 0.0);
        assert!(lv["minorityLeakagePct"].as_f64().unwrap() > 0.0);

        // 3. `sumi_market_topdown_radar` includes 5-phase `tacticalPhase` and stays <= 6,144 B
        let radar_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 933,
            "method": "tools/call",
            "params": {
                "name": "sumi_market_topdown_radar",
                "arguments": {}
            }
        });
        let radar_raw =
            handle_jsonrpc_line(&radar_req.to_string(), Some(&db_path), Some(&data_dir)).unwrap();
        assert!(
            radar_raw.len() <= 6_144,
            "sumi_market_topdown_radar JSON-RPC envelope must remain <= 6,144 B (got {})",
            radar_raw.len()
        );
        let radar_env: Value = serde_json::from_str(&radar_raw).unwrap();
        let radar_body: Value =
            serde_json::from_str(radar_env["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        let phase_num = radar_body["tacticalPhase"]["phaseNumber"].as_u64().unwrap();
        assert!((1..=5).contains(&phase_num));

        // 4. `sumi_strategy_fit_ranker` marks `S2` as `deprecatedForLiveCapital: true`, never picks `S2` as `bestPlaybook`, and stays <= 6,144 B
        let rank_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 934,
            "method": "tools/call",
            "params": {
                "name": "sumi_strategy_fit_ranker",
                "arguments": { "symbol": "HOSE:FPT" }
            }
        });
        let rank_raw =
            handle_jsonrpc_line(&rank_req.to_string(), Some(&db_path), Some(&data_dir)).unwrap();
        assert!(
            rank_raw.len() <= 6_144,
            "sumi_strategy_fit_ranker JSON-RPC envelope must remain <= 6,144 B (got {})",
            rank_raw.len()
        );
        let rank_env: Value = serde_json::from_str(&rank_raw).unwrap();
        let rank_body: Value =
            serde_json::from_str(rank_env["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_ne!(rank_body["bestPlaybook"].as_str(), Some("S2"));
        let rankings = rank_body["rankings"].as_array().unwrap();
        let s2_entry = rankings
            .iter()
            .find(|r| r["playbook"].as_str() == Some("S2"))
            .expect("S2 archival benchmark row in rankings");
        assert_eq!(s2_entry["deprecatedForLiveCapital"].as_bool(), Some(true));
    }
}
