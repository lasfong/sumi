use std::fmt::Write as _;

use crate::funnel::FunnelRunReport;

#[must_use]
pub fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Renders a 100% self-contained offline HTML report (`0` external JS/CSS/CDN links) with 4 crisp SVG charts
/// and the mandatory **Fox Devil's Advocate (`Phản Biện Cáo`)** panel.
#[must_use]
pub fn render_lab_report_html(rep: &FunnelRunReport, contaminated_holdout: bool) -> String {
    let mut html = String::with_capacity(32_768);
    let status_badge = if contaminated_holdout {
        r#"<span class="badge badge-danger">CONTAMINATED HOLDOUT — CẤM THĂNG CẤP</span>"#
    } else if let Some(ref g7) = rep.gate7_holdout {
        if g7.passed {
            r#"<span class="badge badge-pass">ĐẬU TRỌN 7 TẦNG (PROMOTION READY)</span>"#
        } else {
            r#"<span class="badge badge-danger">BÁC BỎ TẠI TẦNG 7 (SEALED HOLDOUT)</span>"#
        }
    } else if rep.passed_pre_holdout {
        r#"<span class="badge badge-pass">ĐẬU TẦNG 0..6 (HOLDOUT 2025–2026 CÒN NIÊM PHONG)</span>"#
    } else {
        r#"<span class="badge badge-warn">NHÁNH ĐÃ BỊ LOẠI (BRANCH KILLED)</span>"#
    };

    let wfe_pct = rep.gate4_wfo.as_ref().map_or(0.0, |w| w.wfe_pct);
    let deg_pct = rep
        .gate4_wfo
        .as_ref()
        .map_or(100.0, |w| w.return_degradation_pct);
    let cost_pct = (rep.best_discovery.cost_to_gross_edge_ratio * 100.0).min(999.9);
    let dsr_str = rep
        .gate5_dsr
        .as_ref()
        .map_or_else(|| "N/A".to_owned(), |d| format!("{:.1}%", d.dsr_prob_pct));

    let _ = write!(
        html,
        r#"<!DOCTYPE html>
<html lang="vi">
<head>
<meta charset="utf-8" />
<title>Sumi Quant Lab — {title}</title>
<style>
  :root {{
    --bg: #0b1020;
    --panel: #131b31;
    --border: #263252;
    --text: #e7ecf7;
    --muted: #93a3c4;
    --pass: #10b981;
    --warn: #f59e0b;
    --danger: #ef4444;
    --accent: #38bdf8;
  }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0;
    padding: 24px 32px;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    background: var(--bg);
    color: var(--text);
    line-height: 1.5;
  }}
  h1 {{ font-size: 22px; margin: 0 0 6px 0; }}
  h2 {{ font-size: 16px; margin: 0 0 12px 0; color: var(--accent); }}
  .meta {{ color: var(--muted); font-size: 13px; margin-bottom: 18px; }}
  .badge {{
    display: inline-block;
    padding: 4px 10px;
    border-radius: 6px;
    font-size: 12px;
    font-weight: 700;
  }}
  .badge-pass {{ background: rgba(16,185,129,0.18); color: #34d399; border: 1px solid #10b981; }}
  .badge-warn {{ background: rgba(245,158,11,0.18); color: #fbbf24; border: 1px solid #f59e0b; }}
  .badge-danger {{ background: rgba(239,68,68,0.22); color: #f87171; border: 1px solid #ef4444; }}
  .kpi-grid {{
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(175px, 1fr));
    gap: 12px;
    margin-bottom: 20px;
  }}
  .kpi {{
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 12px 14px;
  }}
  .kpi-label {{ color: var(--muted); font-size: 11px; text-transform: uppercase; letter-spacing: 0.04em; }}
  .kpi-val {{ font-size: 19px; font-weight: 700; margin-top: 4px; }}
  .chart-grid {{
    display: grid;
    grid-template-columns: 1fr;
    gap: 18px;
    margin-bottom: 22px;
  }}
  .panel {{
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 16px 18px;
  }}
  .fox-box {{
    background: rgba(245,158,11,0.08);
    border: 1px solid #f59e0b;
    border-radius: 10px;
    padding: 16px 18px;
    margin-top: 18px;
  }}
  .fox-box h2 {{ color: #fbbf24; }}
  table {{
    width: 100%;
    border-collapse: collapse;
    font-size: 12.5px;
    margin-top: 8px;
  }}
  th, td {{
    border-bottom: 1px solid var(--border);
    padding: 7px 9px;
    text-align: left;
  }}
  th {{ color: var(--muted); font-weight: 600; }}
  svg {{ width: 100%; height: auto; display: block; }}
</style>
</head>
<body>
  <div style="display:flex;justify-content:space-between;align-items:flex-start;gap:16px;flex-wrap:wrap;">
    <div>
      <h1>{title}</h1>
      <div class="meta">
        Lineage: <code>{lineage}</code> · Họ: <code>{family}</code> · Vai trò: <code>{role}</code><br/>
        Spec SHA-256: <code>{spec_sha}</code> · Dataset SHA-256: <code>{ds_sha}</code> · Thời gian chạy: <strong>{elapsed} ms</strong>
      </div>
    </div>
    <div>{status_badge}</div>
  </div>

  <div class="kpi-grid">
    <div class="kpi"><div class="kpi-label">Lũy kế Phép thử (M_batch / M_total)</div><div class="kpi-val">{m_batch} / {m_total}</div></div>
    <div class="kpi"><div class="kpi-label">Lệnh 8-Slot / Tổng Kèo (Từ chối)</div><div class="kpi-val">{trades} / {sig_trades} ({rej_trades})</div></div>
    <div class="kpi"><div class="kpi-label">CAGR / MaxDD (1 Tỷ · 8 Slot)</div><div class="kpi-val">{cagr:+.1}% / {dd:.1}%</div></div>
    <div class="kpi"><div class="kpi-label">Sharpe (8-Slot) / PF (Cấp Kèo)</div><div class="kpi-val">{sharpe:.2} / {tl_pf:.2}</div></div>
    <div class="kpi"><div class="kpi-label">WFE % / Suy hao OOS %</div><div class="kpi-val">{wfe:.1}% / {deg:.1}%</div></div>
    <div class="kpi"><div class="kpi-label">Cost/Gross % / Avg Kèo %</div><div class="kpi-val">{cost:.1}% / {avg_tr:+.2}%</div></div>
    <div class="kpi"><div class="kpi-label">Deflated Sharpe (DSR)</div><div class="kpi-val">{dsr}</div></div>
  </div>
"#,
        title = escape_html(&rep.title_vi),
        lineage = escape_html(&rep.lineage_id),
        family = escape_html(&rep.family_slug),
        role = rep.role.as_str(),
        spec_sha = &rep.spec_sha256[..rep.spec_sha256.len().min(16)],
        ds_sha = &rep.dataset_sha256[..rep.dataset_sha256.len().min(16)],
        elapsed = rep.elapsed_ms,
        status_badge = status_badge,
        m_batch = rep.batch_trials,
        m_total = rep.cumulative_family_trials,
        trades = rep.best_discovery.num_trades,
        sig_trades = rep.best_discovery.trade_level.num_signal_trades,
        rej_trades = rep.best_discovery.slot_rejected_trades,
        cagr = rep.best_discovery.cagr_pct,
        sharpe = rep.best_discovery.sharpe_ratio,
        tl_pf = rep.best_discovery.trade_level.profit_factor,
        dd = rep.best_discovery.max_drawdown_pct,
        wfe = wfe_pct,
        deg = deg_pct,
        cost = cost_pct,
        avg_tr = rep.best_discovery.trade_level.avg_net_return_pct,
        dsr = dsr_str,
    );

    html.push_str(r#"<div class="chart-grid">"#);

    // Chart 1: 7-Gate Survival Funnel
    html.push_str(
        r#"<div class="panel"><h2>1. Phễu Sinh Tồn 7 Tầng (7-Gate Survival Funnel)</h2>"#,
    );
    html.push_str(&render_svg_funnel_chart(rep));
    html.push_str("</div>");

    // Chart 2: Retail Full-IS Illusion vs Stitched Blind WFO + Holdout Wall
    html.push_str(
        r#"<div class="panel"><h2>2. Ảo Tưởng Full-IS vs. Stitched Blind WFO &amp; Tường Lửa Tập Holdout (2025–2026)</h2>"#,
    );
    html.push_str(&render_svg_equity_vs_wfo_chart(rep));
    html.push_str("</div>");

    // Chart 3: Sequential Rule-by-Rule Marginal Edge Bar Chart
    html.push_str(
        r#"<div class="panel"><h2>3. Đóng Góp Biên Từng Quy Tắc (Rule-by-Rule Marginal Edge &amp; Anti-Superstition Ablation)</h2>"#,
    );
    html.push_str(&render_svg_ablation_chart(rep));
    html.push_str("</div>");

    // Chart 4: Neighbor Plateau Stability Grid & 500x Block Bootstrap Drawdown Distribution
    html.push_str(
        r#"<div class="panel"><h2>4. Bề Mặt Ổn Định Lân Cận (±1 Step Plateau) &amp; Phân Phối Sụt Giảm 500x Stationary Block Bootstrap</h2>"#,
    );
    html.push_str(&render_svg_plateau_and_bootstrap_chart(rep));
    html.push_str("</div>");

    html.push_str("</div>");

    // Top Gate 1 variants table
    html.push_str(r#"<div class="panel"><h2>Bảng Tóm Tắt Biến Thể Quét Đầu Bảng (Discovery 2010–2024)</h2><table><thead><tr><th>Ứng viên (Dials)</th><th>Số lệnh</th><th>Lãi ròng (VND)</th><th>Return %</th><th>Sharpe</th><th>MaxDD %</th><th>PF</th><th>Cost/Gross %</th><th>Tầng 1</th></tr></thead><tbody>"#);
    for row in &rep.gate1_top_rows {
        let _ = write!(
            html,
            "<tr><td><code>{}</code></td><td>{}</td><td>{:.0}</td><td>{:+.2}%</td><td>{:.2}</td><td>{:.2}%</td><td>{:.2}</td><td>{:.1}%</td><td>{}</td></tr>",
            escape_html(&row.label),
            row.num_trades,
            row.realized_net_profit,
            row.total_return_pct,
            row.sharpe_ratio,
            row.max_drawdown_pct,
            row.profit_factor,
            (row.cost_to_gross_edge_ratio * 100.0).min(999.9),
            if row.passed { "PASS" } else { "KILL" },
        );
    }
    html.push_str("</tbody></table></div>");

    // Mandatory Fox Devil's Advocate
    html.push_str(
        r#"<div class="fox-box"><h2>🦊 Phản Biện Cáo (Fox Devil&#39;s Advocate)</h2><ul>"#,
    );
    for note in &rep.fox_devils_advocate_vi {
        let _ = write!(html, "<li>{}</li>", escape_html(note));
    }
    html.push_str("</ul></div></body></html>\n");
    html
}

fn render_svg_funnel_chart(rep: &FunnelRunReport) -> String {
    let stages = &rep.survival_funnel;
    let max_cnt = stages.first().map_or(1, |s| s.survivors.max(1)) as f64;
    let row_h = 32.0_f64;
    let mut stages_vec = stages.clone();
    if let Some(ref g7) = rep.gate7_holdout {
        stages_vec.push(crate::funnel::GateCountStage {
            gate_index: 7,
            gate_name: "Tầng 7 · One-Shot Sealed Holdout (2025–2026)".to_owned(),
            survivors: usize::from(g7.passed),
        });
    }
    let height = (stages_vec.len() as f64) * row_h + 24.0;
    let mut svg =
        format!(r##"<svg viewBox="0 0 880 {height:.0}" xmlns="http://www.w3.org/2000/svg">"##);
    for (idx, st) in stages_vec.iter().enumerate() {
        let y = 12.0 + (idx as f64) * row_h;
        let ratio = (st.survivors as f64 / max_cnt).clamp(0.0, 1.0);
        let bar_w = (ratio * 500.0).max(if st.survivors > 0 { 6.0 } else { 2.0 });
        let color = if st.survivors == 0 {
            "#ef4444"
        } else if idx + 1 == stages_vec.len() && rep.passed_pre_holdout {
            "#10b981"
        } else {
            "#38bdf8"
        };
        let _ = write!(
            svg,
            r##"<text x="8" y="{ty:.1}" fill="#cbd5e1" font-size="12">{name}</text>
<rect x="275" y="{ry:.1}" width="500" height="20" rx="4" fill="#1e293b"/>
<rect x="275" y="{ry:.1}" width="{bar_w:.1}" height="20" rx="4" fill="{color}"/>
<text x="788" y="{ty:.1}" fill="#e2e8f0" font-size="12" font-weight="700">{cnt} ({pct:.0}%)</text>"##,
            ty = y + 14.0,
            ry = y,
            name = escape_html(&st.gate_name),
            bar_w = bar_w,
            color = color,
            cnt = st.survivors,
            pct = ratio * 100.0,
        );
    }
    svg.push_str("</svg>");
    svg
}

fn render_svg_equity_vs_wfo_chart(rep: &FunnelRunReport) -> String {
    let mut svg = String::from(
        r##"<svg viewBox="0 0 880 260" xmlns="http://www.w3.org/2000/svg">
<rect x="0" y="0" width="880" height="260" rx="6" fill="#0f172a"/>"##,
    );

    let plot_x0 = 54.0_f64;
    let plot_w_disc = 640.0_f64;
    let holdout_x = plot_x0 + plot_w_disc;
    let plot_x_end = 856.0_f64;
    let plot_y0 = 24.0_f64;
    let plot_h = 200.0_f64;

    let mut min_v = 85.0_f64;
    let mut max_v = 115.0_f64;
    for &(_, v) in rep
        .retail_full_is_curve
        .iter()
        .chain(rep.stitched_wfo_oos_curve.iter())
        .chain(rep.holdout_curve.iter())
    {
        if v.is_finite() {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
    }
    let span_v = (max_v - min_v).max(10.0);
    let map_y = |v: f64| -> f64 { plot_y0 + plot_h - ((v - min_v) / span_v) * plot_h };

    // Baseline 100 horizontal guide
    let y100 = map_y(100.0);
    let _ = write!(
        svg,
        r##"<line x1="{plot_x0}" y1="{y100:.1}" x2="{plot_x_end}" y2="{y100:.1}" stroke="#334155" stroke-dasharray="3,3"/>
<text x="10" y="{ty:.1}" fill="#94a3b8" font-size="11">NAV 100</text>"##,
        ty = y100 + 4.0
    );

    let build_ts_poly =
        |pts: &[(i64, f64)], min_ts: i64, max_ts: i64, x_start: f64, width: f64| -> String {
            if pts.len() < 2 {
                return String::new();
            }
            let span_ts = (max_ts - min_ts).max(1) as f64;
            let mut s = String::new();
            for &(ts, val) in pts {
                let frac = ((ts - min_ts) as f64 / span_ts).clamp(0.0, 1.0);
                let x = x_start + frac * width;
                let y = map_y(val);
                let _ = write!(s, "{x:.1},{y:.1} ");
            }
            s
        };

    let disc_min_ts = rep
        .retail_full_is_curve
        .first()
        .or_else(|| rep.stitched_wfo_oos_curve.first())
        .map_or(0, |p| p.0);
    let disc_max_ts = rep
        .retail_full_is_curve
        .last()
        .map(|p| p.0)
        .into_iter()
        .chain(rep.stitched_wfo_oos_curve.last().map(|p| p.0))
        .max()
        .unwrap_or(disc_min_ts + 1)
        .max(disc_min_ts + 1);

    let is_poly = build_ts_poly(
        &rep.retail_full_is_curve,
        disc_min_ts,
        disc_max_ts,
        plot_x0,
        plot_w_disc,
    );
    if !is_poly.is_empty() {
        let _ = write!(
            svg,
            r##"<polyline fill="none" stroke="#94a3b8" stroke-width="1.6" stroke-dasharray="4,3" points="{is_poly}"/>"##
        );
    }
    let oos_poly = build_ts_poly(
        &rep.stitched_wfo_oos_curve,
        disc_min_ts,
        disc_max_ts,
        plot_x0,
        plot_w_disc,
    );
    if !oos_poly.is_empty() {
        let _ = write!(
            svg,
            r##"<polyline fill="none" stroke="#38bdf8" stroke-width="2.3" points="{oos_poly}"/>"##
        );
    }

    // Dashed vertical Holdout firewall (`2025-01-01`)
    let _ = write!(
        svg,
        r##"<rect x="{holdout_x:.1}" y="{plot_y0:.1}" width="{hw:.1}" height="{plot_h:.1}" fill="rgba(245,158,11,0.07)"/>
<line x1="{holdout_x:.1}" y1="{plot_y0:.1}" x2="{holdout_x:.1}" y2="{yb:.1}" stroke="#f59e0b" stroke-width="2" stroke-dasharray="6,4"/>
<text x="{tx:.1}" y="38" fill="#fbbf24" font-size="11" font-weight="700">HOLDOUT 2025–2026</text>"##,
        hw = plot_x_end - holdout_x,
        yb = plot_y0 + plot_h,
        tx = holdout_x + 10.0,
    );

    if rep.holdout_curve.len() >= 2 {
        let h_min_ts = rep
            .holdout_curve
            .first()
            .map_or(rep.holdout_start_ts_sec, |p| p.0);
        let h_max_ts = rep
            .holdout_curve
            .last()
            .map_or(h_min_ts + 1, |p| p.0)
            .max(h_min_ts + 1);
        let h_poly = build_ts_poly(
            &rep.holdout_curve,
            h_min_ts,
            h_max_ts,
            holdout_x,
            plot_x_end - holdout_x,
        );
        let _ = write!(
            svg,
            r##"<polyline fill="none" stroke="#10b981" stroke-width="2.4" points="{h_poly}"/>"##
        );
    } else {
        let _ = write!(
            svg,
            r##"<text x="{tx:.1}" y="130" fill="#94a3b8" font-size="11">[NIÊM PHONG — 0 BYTE READ]</text>"##,
            tx = holdout_x + 12.0,
        );
    }

    svg.push_str(
        r##"<text x="58" y="246" fill="#94a3b8" font-size="11">--- Xám đứt: Retail Full-IS (2010–2024)   ─── Xanh: Stitched Blind WFO (5 Folds)   ┆ Vàng đứt: Ranh giới Holdout 2025–2026</text></svg>"##,
    );
    svg
}

fn render_svg_ablation_chart(rep: &FunnelRunReport) -> String {
    let Some(ref abl) = rep.gate2_ablation else {
        return r##"<svg viewBox="0 0 880 90" xmlns="http://www.w3.org/2000/svg"><text x="16" y="48" fill="#94a3b8" font-size="13">Chưa chạy Tầng 2 (ứng viên đã bị chặn sớm ở Tầng 0–1).</text></svg>"##
            .to_owned();
    };

    let rows = &abl.sequential_ladder;
    let h = (rows.len() as f64) * 34.0 + (abl.leave_one_out.len() as f64) * 30.0 + 36.0;
    let max_sh = rows
        .iter()
        .map(|r| r.sharpe_ratio.abs())
        .fold(1.0_f64, f64::max);

    let mut svg = format!(r##"<svg viewBox="0 0 880 {h:.0}" xmlns="http://www.w3.org/2000/svg">"##);
    for (idx, r) in rows.iter().enumerate() {
        let y = 12.0 + (idx as f64) * 34.0;
        let w = ((r.sharpe_ratio.max(0.0) / max_sh) * 360.0).max(4.0);
        let color = if idx == 0 {
            "#64748b"
        } else if r.delta_sharpe_vs_prev > 0.0 || r.dd_reduction_vs_prev_pct >= 1.5 {
            "#10b981"
        } else {
            "#ef4444"
        };
        let _ = write!(
            svg,
            r##"<text x="8" y="{ty:.1}" fill="#cbd5e1" font-size="12">{lbl}</text>
<rect x="290" y="{y:.1}" width="{w:.1}" height="20" rx="4" fill="{color}"/>
<text x="665" y="{ty:.1}" fill="#e2e8f0" font-size="12">Sharpe {sh:.2} (Δ{dsh:+.2}) · DD {dd:.1}% · N={n}</text>"##,
            ty = y + 14.0,
            lbl = escape_html(&r.step_label),
            w = w,
            color = color,
            sh = r.sharpe_ratio,
            dsh = r.delta_sharpe_vs_prev,
            dd = r.max_drawdown_pct,
            n = r.num_trades,
        );
    }

    let loo_y0 = 18.0 + (rows.len() as f64) * 34.0;
    for (idx, loo) in abl.leave_one_out.iter().enumerate() {
        let y = loo_y0 + (idx as f64) * 28.0;
        let col = if loo.is_redundant_superstition {
            "#f87171"
        } else {
            "#34d399"
        };
        let _ = write!(
            svg,
            r##"<text x="8" y="{y:.1}" fill="{col}" font-size="12" font-weight="600">[{badge}] {rule}: {note}</text>"##,
            badge = escape_html(&loo.status_badge),
            rule = escape_html(&loo.rule_name),
            note = escape_html(&loo.note_vi),
        );
    }
    svg.push_str("</svg>");
    svg
}

fn render_svg_plateau_and_bootstrap_chart(rep: &FunnelRunReport) -> String {
    let mut svg = String::from(
        r##"<svg viewBox="0 0 880 230" xmlns="http://www.w3.org/2000/svg">
<rect x="0" y="0" width="425" height="230" rx="6" fill="#0f172a"/>
<rect x="445" y="0" width="435" height="230" rx="6" fill="#0f172a"/>
<text x="14" y="22" fill="#38bdf8" font-size="12" font-weight="700">Lưới Ổn Định Lân Cận (±1 Step Neighbors)</text>
<text x="459" y="22" fill="#38bdf8" font-size="12" font-weight="700">500x Block Bootstrap MaxDD Distribution (Ngưỡng 35%)</text>"##,
    );

    if let Some(ref g3) = rep.gate3_plateau {
        let cols = 3_usize;
        for (idx, cell) in g3.cells.iter().take(9).enumerate() {
            let r = idx / cols;
            let c = idx % cols;
            let x = 14.0 + (c as f64) * 134.0;
            let y = 36.0 + (r as f64) * 54.0;
            let fill = if cell.profitable {
                "rgba(16,185,129,0.22)"
            } else {
                "rgba(239,68,68,0.22)"
            };
            let stroke = if cell.is_center { "#38bdf8" } else { "#334155" };
            let tag = if cell.is_center {
                "★ CENTER"
            } else {
                "±1 STEP"
            };
            let _ = write!(
                svg,
                r##"<rect x="{x:.1}" y="{y:.1}" width="124" height="46" rx="5" fill="{fill}" stroke="{stroke}" stroke-width="1.5"/>
<text x="{tx:.1}" y="{ty1:.1}" fill="#cbd5e1" font-size="10">{tag} · Sh {sh:.2}</text>
<text x="{tx:.1}" y="{ty2:.1}" fill="#f8fafc" font-size="11" font-weight="700">Ret {ret:+.1}%</text>"##,
                tx = x + 8.0,
                ty1 = y + 17.0,
                ty2 = y + 34.0,
                sh = cell.sharpe_ratio,
                ret = cell.total_return_pct,
            );
        }
        let _ = write!(
            svg,
            r##"<text x="14" y="216" fill="#94a3b8" font-size="11">Lân cận có lãi: {}/{} ({:.0}%) · Median Sharpe: {:.2}</text>"##,
            g3.profitable_neighbors,
            g3.neighbor_count,
            g3.profitable_neighbor_ratio * 100.0,
            g3.median_neighbor_sharpe
        );
    } else {
        svg.push_str(
            r##"<text x="14" y="115" fill="#94a3b8" font-size="12">Chưa tới Tầng 3.</text>"##,
        );
    }

    if let Some(ref boot) = rep.gate5_bootstrap {
        let max_cnt = boot
            .histogram_bins
            .iter()
            .map(|b| b.2)
            .max()
            .unwrap_or(1)
            .max(1) as f64;
        let max_hi = boot.histogram_bins.last().map_or(40.0, |b| b.1.max(40.0));
        let chart_x0 = 462.0_f64;
        let chart_w = 395.0_f64;
        let base_y = 192.0_f64;
        let bar_w = chart_w / (boot.histogram_bins.len().max(1) as f64) - 4.0;

        for (i, &(lo, _hi, cnt)) in boot.histogram_bins.iter().enumerate() {
            let x = chart_x0 + (i as f64) * (bar_w + 4.0);
            let h = ((cnt as f64 / max_cnt) * 140.0).max(if cnt > 0 { 2.0 } else { 0.0 });
            let y = base_y - h;
            let col = if lo >= 35.0 { "#ef4444" } else { "#38bdf8" };
            let _ = write!(
                svg,
                r##"<rect x="{x:.1}" y="{y:.1}" width="{bar_w:.1}" height="{h:.1}" rx="2" fill="{col}"/>"##
            );
        }
        let ruin_x = chart_x0 + (35.0 / max_hi).clamp(0.0, 1.0) * chart_w;
        let _ = write!(
            svg,
            r##"<line x1="{ruin_x:.1}" y1="36" x2="{ruin_x:.1}" y2="{base_y:.1}" stroke="#ef4444" stroke-width="2" stroke-dasharray="4,3"/>
<text x="{tx:.1}" y="48" fill="#f87171" font-size="10" font-weight="700">35% DD Ruin</text>
<text x="459" y="216" fill="#94a3b8" font-size="11">P50 DD: {:.1}% · P95 DD: {:.1}% · Prob(DD &gt;= 35%): {:.2}%</text>"##,
            boot.p50_max_dd_pct,
            boot.p95_max_dd_pct,
            boot.prob_ruin_35dd_pct,
            tx = (ruin_x - 68.0).max(460.0),
        );
    } else {
        svg.push_str(
            r##"<text x="459" y="115" fill="#94a3b8" font-size="12">Chưa tới Tầng 5 (500x Block Bootstrap).</text>"##,
        );
    }

    svg.push_str("</svg>");
    svg
}
