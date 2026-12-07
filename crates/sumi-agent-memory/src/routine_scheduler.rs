//! Vietnam-Calendar-Aware Routine Scheduler, Automatic Checklists, 5-Second Reflection,
//! Targeted `Dojo Replay` Suggester, Natural-Language Reminders & `Discipline Streak 🔥`
//! (`Sumi v3.4.0` Wave 3).
//!
//! Strictly adheres to `VIETNAM_HOLIDAYS_V1` (`UTC+7`):
//! - Never nags on Saturdays, Sundays (except `20:00` Sunday Weekly Review), or Lunar/National
//!   exchange holidays, and never breaks `Discipline Streak 🔥` across non-trading days.
//! - Lightweight `CompanionRoutineSyncPayloadV1` syncs checklists, streak, prefs & reminders
//!   via `SumiWorkspacePayloadV1` without EVER including raw broker transactions.

use chrono::{
    Datelike, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Weekday,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use sumi_core::data::{civil_from_days, days_from_civil};
use sumi_core::forensics::RealTradeCampaign;
use sumi_core::journal::market_rules::{
    is_vn_exchange_holiday_ymd, is_vn_exchange_trading_day_days,
};

use crate::{MemoryResult, SumiAgentMemoryStore, sqlite_table_exists};

// ============================================================================
// Public DTOs
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VietnamRoutinePhase {
    MorningBriefing0840,
    IntradayCalmMode,
    AfternoonReview1510,
    SundayWeeklyReview,
    HolidayOrOffHours,
}

impl VietnamRoutinePhase {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MorningBriefing0840 => "morning_0840",
            Self::IntradayCalmMode => "intraday_calm_0900_1445",
            Self::AfternoonReview1510 => "afternoon_1510",
            Self::SundayWeeklyReview => "sunday_2000",
            Self::HolidayOrOffHours => "holiday_or_off_hours",
        }
    }

    #[must_use]
    pub const fn label_vi(&self) -> &'static str {
        match self {
            Self::MorningBriefing0840 => "08:40 · Bản Tin Cà Phê Sáng & Khóa Kế Hoạch (3 phút)",
            Self::IntradayCalmMode => "09:00–14:45 · Chế Độ Tĩnh Tâm Chống Nhiễu Bảng Điện",
            Self::AfternoonReview1510 => "15:10 · Đồng Bộ Cuối Ngày, Phản Tư 5 Giây & 1 Ván Dojo",
            Self::SundayWeeklyReview => "20:00 Chủ Nhật · Tổng Kết Tuần & Lên Lịch Tuần Mới",
            Self::HolidayOrOffHours => "Ngoài Giờ / Nghỉ Lễ Sàn Chứng Khoán Việt Nam",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedDojoReplayDto {
    pub campaign_id: String,
    pub symbol: String,
    pub canonical_ticker: String,
    pub entry_date: String,
    pub mistake_short_code: String,
    pub mistake_title_vi: String,
    pub historical_pnl_vnd: f64,
    pub prompt_vi: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionDailyChecklistDto {
    pub trading_date: String,
    pub is_vn_trading_day: bool,
    pub step1_macro_9ball_done: bool,
    pub step2_portfolio_sl_done: bool,
    pub step3_top_mistake_pledge_done: bool,
    pub top_mistake_code: Option<String>,
    pub top_mistake_title_vi: Option<String>,
    pub today_new_fills_count: usize,
    /// `None` | `Some("A_PLANNED" | "B_FOMO" | "C_IMPULSE")`
    pub eod_5s_choice: Option<String>,
    pub dojo_replay_done: bool,
    pub suggested_dojo_replay: Option<SuggestedDojoReplayDto>,
    pub completed_steps_count: usize,
    pub total_required_steps: usize,
    pub day_completed: bool,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionRoutinePrefsDto {
    pub calm_mode_intraday: bool,
    pub macos_notifications_enabled: bool,
    pub telegram_notifications_enabled: bool,
    pub current_streak_days: u32,
    pub best_streak_days: u32,
    pub last_completed_trading_date: Option<String>,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionReminderItemDto {
    pub reminder_id: String,
    pub title: String,
    pub symbol: Option<String>,
    pub trigger_price_vnd: Option<f64>,
    pub scheduled_at_ict: String,
    pub scheduled_epoch_ms: i64,
    /// `"once"` | `"daily_0840"` | `"daily_1510"` | `"sunday_2000"`
    pub recurrence: String,
    pub channels: Vec<String>,
    /// `"pending"` | `"fired"` | `"dismissed"`
    pub status: String,
    pub source_prompt: String,
    pub created_at_ms: i64,
    pub fired_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionRoutineStatusDto {
    pub now_ict_iso: String,
    pub trading_date: String,
    pub is_vn_trading_day: bool,
    pub is_vn_holiday: bool,
    pub phase: VietnamRoutinePhase,
    pub phase_code: String,
    pub phase_label_vi: String,
    pub suppress_non_urgent_alerts: bool,
    pub urgent_override_active: bool,
    pub urgent_override_reason_vi: Option<String>,
    pub nine_ball_ceiling_code: String,
    pub guard_change_alert: bool,
    pub checklist: CompanionDailyChecklistDto,
    pub prefs: CompanionRoutinePrefsDto,
    pub pending_reminders: Vec<CompanionReminderItemDto>,
    pub due_reminders: Vec<CompanionReminderItemDto>,
    pub weekly_compliance_pct: Option<f64>,
    pub coach_headline_vi: String,
}

/// Lightweight cross-device sync payload embedded into `SumiWorkspacePayloadV1`.
/// Strictly contains 0 raw broker transactions (`AGENTS.md` & Wave 3 contract).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionRoutineSyncPayloadV1 {
    pub prefs: Option<CompanionRoutinePrefsDto>,
    #[serde(default)]
    pub recent_checklists: Vec<CompanionDailyChecklistRowSync>,
    #[serde(default)]
    pub reminders: Vec<CompanionReminderItemDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionDailyChecklistRowSync {
    pub trading_date: String,
    pub step1_macro_9ball_done: bool,
    pub step2_portfolio_sl_done: bool,
    pub step3_top_mistake_pledge_done: bool,
    pub top_mistake_code: Option<String>,
    pub eod_5s_choice: Option<String>,
    pub dojo_replay_done: bool,
    pub day_completed: bool,
    pub updated_at_ms: i64,
}

// ============================================================================
// SQLite DDL
// ============================================================================

pub(crate) const ROUTINE_SCHEDULER_DDL: &str = "
    CREATE TABLE IF NOT EXISTS companion_routine_prefs (
        id                             INTEGER PRIMARY KEY CHECK (id = 1),
        calm_mode_intraday             INTEGER NOT NULL DEFAULT 1,
        macos_notifications_enabled    INTEGER NOT NULL DEFAULT 1,
        telegram_notifications_enabled INTEGER NOT NULL DEFAULT 0,
        current_streak_days            INTEGER NOT NULL DEFAULT 0,
        best_streak_days               INTEGER NOT NULL DEFAULT 0,
        last_completed_trading_date    TEXT,
        updated_at_ms                  INTEGER NOT NULL DEFAULT 0
    );

    CREATE TABLE IF NOT EXISTS companion_daily_checklists (
        trading_date                  TEXT PRIMARY KEY,
        step1_macro_9ball_done        INTEGER NOT NULL DEFAULT 0,
        step2_portfolio_sl_done       INTEGER NOT NULL DEFAULT 0,
        step3_top_mistake_pledge_done INTEGER NOT NULL DEFAULT 0,
        top_mistake_code              TEXT,
        eod_5s_choice                 TEXT,
        dojo_replay_done              INTEGER NOT NULL DEFAULT 0,
        day_completed                 INTEGER NOT NULL DEFAULT 0,
        updated_at_ms                 INTEGER NOT NULL DEFAULT 0
    );

    CREATE TABLE IF NOT EXISTS companion_reminders (
        reminder_id        TEXT PRIMARY KEY,
        title              TEXT NOT NULL,
        symbol             TEXT,
        trigger_price_vnd  REAL,
        scheduled_at_ict   TEXT NOT NULL,
        scheduled_epoch_ms INTEGER NOT NULL,
        recurrence         TEXT NOT NULL DEFAULT 'once',
        channels_json      TEXT NOT NULL DEFAULT '[\"in_app\",\"macos\"]',
        status             TEXT NOT NULL DEFAULT 'pending',
        source_prompt      TEXT NOT NULL DEFAULT '',
        created_at_ms      INTEGER NOT NULL,
        fired_at_ms        INTEGER
    );
    CREATE INDEX IF NOT EXISTS idx_companion_reminders_status_due
        ON companion_reminders(status, scheduled_epoch_ms);
";

fn ict_offset() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).expect("UTC+7 valid")
}

#[must_use]
pub fn utc_ms_to_ict_datetime(now_utc_ms: i64) -> chrono::DateTime<FixedOffset> {
    let off = ict_offset();
    off.timestamp_millis_opt(now_utc_ms)
        .single()
        .unwrap_or_else(|| off.timestamp_millis_opt(1_765_000_000_000).unwrap())
}

#[must_use]
pub fn next_vn_trading_day_on_or_after(mut date: NaiveDate) -> NaiveDate {
    for _ in 0..30 {
        let days = days_from_civil(date.year(), date.month(), date.day());
        if is_vn_exchange_trading_day_days(days) {
            return date;
        }
        date = date.succ_opt().unwrap_or(date);
    }
    date
}

#[must_use]
pub fn prev_vn_trading_day_strictly_before(mut date: NaiveDate) -> NaiveDate {
    for _ in 0..30 {
        date = date.pred_opt().unwrap_or(date);
        let days = days_from_civil(date.year(), date.month(), date.day());
        if is_vn_exchange_trading_day_days(days) {
            return date;
        }
    }
    date
}

impl SumiAgentMemoryStore {
    pub fn load_companion_routine_prefs(&self) -> MemoryResult<CompanionRoutinePrefsDto> {
        let default_prefs = CompanionRoutinePrefsDto {
            calm_mode_intraday: true,
            macos_notifications_enabled: true,
            telegram_notifications_enabled: false,
            current_streak_days: 0,
            best_streak_days: 0,
            last_completed_trading_date: None,
            updated_at_ms: 0,
        };
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "companion_routine_prefs")? {
            return Ok(default_prefs);
        }
        let row = conn
            .query_row(
                "SELECT calm_mode_intraday, macos_notifications_enabled, telegram_notifications_enabled,
                        current_streak_days, best_streak_days, last_completed_trading_date, updated_at_ms
                 FROM companion_routine_prefs WHERE id = 1",
                [],
                |r| {
                    Ok(CompanionRoutinePrefsDto {
                        calm_mode_intraday: r.get::<_, i32>(0)? != 0,
                        macos_notifications_enabled: r.get::<_, i32>(1)? != 0,
                        telegram_notifications_enabled: r.get::<_, i32>(2)? != 0,
                        current_streak_days: r.get::<_, i64>(3)?.max(0) as u32,
                        best_streak_days: r.get::<_, i64>(4)?.max(0) as u32,
                        last_completed_trading_date: r.get(5)?,
                        updated_at_ms: r.get(6)?,
                    })
                },
            )
            .optional()?;
        Ok(row.unwrap_or(default_prefs))
    }

    pub fn update_companion_routine_prefs(
        &self,
        calm_mode_intraday: Option<bool>,
        macos_notifications_enabled: Option<bool>,
        telegram_notifications_enabled: Option<bool>,
        now_utc_ms: i64,
    ) -> MemoryResult<CompanionRoutinePrefsDto> {
        let mut cur = self.load_companion_routine_prefs()?;
        if let Some(v) = calm_mode_intraday {
            cur.calm_mode_intraday = v;
        }
        if let Some(v) = macos_notifications_enabled {
            cur.macos_notifications_enabled = v;
        }
        if let Some(v) = telegram_notifications_enabled {
            cur.telegram_notifications_enabled = v;
        }
        cur.updated_at_ms = now_utc_ms;
        self.save_companion_routine_prefs(&cur)?;
        Ok(cur)
    }

    fn save_companion_routine_prefs(&self, p: &CompanionRoutinePrefsDto) -> MemoryResult<()> {
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO companion_routine_prefs (
                id, calm_mode_intraday, macos_notifications_enabled, telegram_notifications_enabled,
                current_streak_days, best_streak_days, last_completed_trading_date, updated_at_ms
             ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                calm_mode_intraday             = excluded.calm_mode_intraday,
                macos_notifications_enabled    = excluded.macos_notifications_enabled,
                telegram_notifications_enabled = excluded.telegram_notifications_enabled,
                current_streak_days            = excluded.current_streak_days,
                best_streak_days               = excluded.best_streak_days,
                last_completed_trading_date    = excluded.last_completed_trading_date,
                updated_at_ms                  = excluded.updated_at_ms",
            params![
                i32::from(p.calm_mode_intraday),
                i32::from(p.macos_notifications_enabled),
                i32::from(p.telegram_notifications_enabled),
                i64::from(p.current_streak_days),
                i64::from(p.best_streak_days),
                p.last_completed_trading_date,
                p.updated_at_ms,
            ],
        )?;
        Ok(())
    }

    /// Evaluates the full Vietnam-Calendar-Aware Routine Status (`08:40`, `09:00–14:45` Calm Mode,
    /// `15:10` EOD + 5s Check-in + Dojo Replay, `20:00` Sunday Weekly Review).
    /// When `readonly == true` (`SUMI_MCP_READONLY=1`), performs zero SQLite writes!
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_companion_routine_status(
        &self,
        now_utc_ms: i64,
        nine_ball_ceiling: &str,
        guard_change_alert: bool,
        urgent_holding_sl_count: usize,
        top_mistake_hint: Option<(&str, &str)>,
        forensic_campaigns: &[RealTradeCampaign],
        readonly: bool,
    ) -> MemoryResult<CompanionRoutineStatusDto> {
        let dt_ict = utc_ms_to_ict_datetime(now_utc_ms);
        let date_ict = dt_ict.date_naive();
        let trading_date = date_ict.format("%Y-%m-%d").to_string();
        let ict_days = days_from_civil(date_ict.year(), date_ict.month(), date_ict.day());
        let is_holiday =
            is_vn_exchange_holiday_ymd(date_ict.year(), date_ict.month(), date_ict.day());
        let is_trading_day = is_vn_exchange_trading_day_days(ict_days);

        let hm = dt_ict.hour() * 60 + dt_ict.minute();
        let phase = if date_ict.weekday() == Weekday::Sun && hm >= 19 * 60 + 30 {
            VietnamRoutinePhase::SundayWeeklyReview
        } else if !is_trading_day {
            VietnamRoutinePhase::HolidayOrOffHours
        } else if (7 * 60..9 * 60).contains(&hm) {
            VietnamRoutinePhase::MorningBriefing0840
        } else if (9 * 60..14 * 60 + 45).contains(&hm) {
            VietnamRoutinePhase::IntradayCalmMode
        } else if hm >= 14 * 60 + 45 {
            VietnamRoutinePhase::AfternoonReview1510
        } else {
            VietnamRoutinePhase::HolidayOrOffHours
        };

        let mut prefs = self.load_companion_routine_prefs()?;

        // Check how many real broker fills occurred on `trading_date`
        let today_fills_cnt = self
            .load_cached_broker_transactions(Some(&trading_date), Some(&trading_date), None)
            .map(|v| {
                v.iter()
                    .filter(|t| matches!(t.order_side.as_str(), "BUY" | "SELL"))
                    .count()
            })
            .unwrap_or(0);

        let eff_readonly = readonly || self.is_readonly();
        let conn = self.connect()?;
        let existing_row = if sqlite_table_exists(&conn, "companion_daily_checklists")? {
            conn.query_row(
                "SELECT step1_macro_9ball_done, step2_portfolio_sl_done, step3_top_mistake_pledge_done,
                        top_mistake_code, eod_5s_choice, dojo_replay_done, day_completed, updated_at_ms
                 FROM companion_daily_checklists WHERE trading_date = ?1",
                params![trading_date],
                |r| {
                    Ok((
                        r.get::<_, i32>(0)? != 0,
                        r.get::<_, i32>(1)? != 0,
                        r.get::<_, i32>(2)? != 0,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, i32>(5)? != 0,
                        r.get::<_, i32>(6)? != 0,
                        r.get::<_, i64>(7)?,
                    ))
                },
            )
            .optional()?
        } else {
            None
        };
        drop(conn);

        let (
            mut s1_done,
            s2_done,
            s3_done,
            mut top_code_saved,
            eod_choice,
            dojo_done,
            mut day_completed,
            mut row_updated_ms,
        ) = existing_row.unwrap_or((false, false, false, None, None, false, false, now_utc_ms));

        let (hint_code, hint_title) = match top_mistake_hint {
            Some((c, t)) => (Some(c.to_owned()), Some(t.to_owned())),
            None => (
                Some("M02".to_owned()),
                Some("Đua Lệnh FOMO Giá Xanh/Trần · Lưng Chừng Xa Nền".to_owned()),
            ),
        };
        if top_code_saved.is_none() {
            top_code_saved = hint_code.clone();
        }

        // Auto-tick Step 1 (`Xem trần vốn 9 Quả Bóng`) on open trading days once macro ceiling is read
        if is_trading_day && !nine_ball_ceiling.trim().is_empty() && !s1_done {
            s1_done = true;
            row_updated_ms = now_utc_ms;
            if !eff_readonly {
                let _ = self.upsert_daily_checklist_row(&CompanionDailyChecklistRowSync {
                    trading_date: trading_date.clone(),
                    step1_macro_9ball_done: s1_done,
                    step2_portfolio_sl_done: s2_done,
                    step3_top_mistake_pledge_done: s3_done,
                    top_mistake_code: top_code_saved.clone(),
                    eod_5s_choice: eod_choice.clone(),
                    dojo_replay_done: dojo_done,
                    day_completed,
                    updated_at_ms: row_updated_ms,
                });
            }
        }

        // `[B10.1]`: Consistent checklist progress & `day_completed`:
        // - On VN trading days: requires all 3 morning discipline steps (`s1 && s2 && s3`) plus 5s reflection if new fills exist.
        // - On non-trading days / holidays: completing a Dojo replay (`dojo_done`) or all 3 steps completes the off-day cleanly (`1/1` or `3/3`).
        let (completed_steps_count, total_required_steps, qualifies_complete) =
            if !is_trading_day && dojo_done && !(s1_done && s2_done && s3_done) {
                (1usize, 1usize, true)
            } else {
                let req = if today_fills_cnt > 0 { 4 } else { 3 };
                let mut cnt = 0usize;
                if s1_done {
                    cnt += 1;
                }
                if s2_done {
                    cnt += 1;
                }
                if s3_done {
                    cnt += 1;
                }
                if today_fills_cnt > 0 && eod_choice.is_some() {
                    cnt += 1;
                }
                let ok =
                    s1_done && s2_done && s3_done && (today_fills_cnt == 0 || eod_choice.is_some());
                (cnt, req, ok)
            };

        if qualifies_complete && !day_completed {
            day_completed = true;
            if !eff_readonly {
                prefs = self.advance_streak_for_completed_day(&trading_date, now_utc_ms)?;
                let _ = self.upsert_daily_checklist_row(&CompanionDailyChecklistRowSync {
                    trading_date: trading_date.clone(),
                    step1_macro_9ball_done: s1_done,
                    step2_portfolio_sl_done: s2_done,
                    step3_top_mistake_pledge_done: s3_done,
                    top_mistake_code: top_code_saved.clone(),
                    eod_5s_choice: eod_choice.clone(),
                    dojo_replay_done: dojo_done,
                    day_completed: true,
                    updated_at_ms: now_utc_ms,
                });
            }
        } else if !qualifies_complete && day_completed {
            day_completed = false;
        }

        let suggested_dojo_replay = pick_targeted_dojo_campaign(
            forensic_campaigns,
            top_code_saved.as_deref(),
            &trading_date,
        );

        let urgent_override_active = guard_change_alert || urgent_holding_sl_count > 0;
        let urgent_override_reason_vi = if guard_change_alert {
            Some(
                "BÁO ĐỘNG ĐỎ `Đổi gác` vĩ mô vừa kích hoạt — rà soát hạ tỷ trọng phòng thủ ngay!"
                    .to_owned(),
            )
        } else if urgent_holding_sl_count > 0 {
            Some(format!(
                "Có {urgent_holding_sl_count} cổ phiếu thật trong danh mục chạm/vi phạm vùng Stop-Loss Keylevel!"
            ))
        } else {
            None
        };
        let suppress_non_urgent_alerts = phase == VietnamRoutinePhase::IntradayCalmMode
            && prefs.calm_mode_intraday
            && !urgent_override_active;

        let pending_reminders = self.list_companion_reminders(Some("pending"), 25)?;
        let fired_reminders = self.list_companion_reminders(Some("fired"), 15)?;
        let recent_fire_window_ms = 12 * 3_600_000_i64;
        let mut due_reminders: Vec<CompanionReminderItemDto> = Vec::new();
        for r in &pending_reminders {
            let recently_fired_recurring = r.recurrence != "once"
                && r.fired_at_ms
                    .is_some_and(|f| f <= now_utc_ms && now_utc_ms - f <= recent_fire_window_ms);
            if r.scheduled_epoch_ms <= now_utc_ms || recently_fired_recurring {
                due_reminders.push(r.clone());
            }
        }
        for r in &fired_reminders {
            let recently_fired_once = r
                .fired_at_ms
                .is_some_and(|f| f <= now_utc_ms && now_utc_ms - f <= recent_fire_window_ms);
            if recently_fired_once
                && !due_reminders
                    .iter()
                    .any(|ex| ex.reminder_id == r.reminder_id)
            {
                due_reminders.push(r.clone());
            }
        }

        let weekly_compliance_pct = self.compute_recent_checklist_compliance_pct(7)?;

        let coach_headline_vi = match phase {
            VietnamRoutinePhase::MorningBriefing0840 => format!(
                "Chào buổi sáng! 9 Quả Bóng hôm nay mở trần vốn `{nine_ball_ceiling}` · Hoàn tất {completed_steps_count}/{total_required_steps} bước Checklist để giữ chuỗi 🔥 {} ngày.",
                prefs.current_streak_days
            ),
            VietnamRoutinePhase::IntradayCalmMode => {
                if let Some(urg) = &urgent_override_reason_vi {
                    format!("⚠️ Cảnh báo khẩn giữa phiên: {urg}")
                } else {
                    "Chế độ Tĩnh tâm đang bật (09:00–14:45): Sumi giữ yên lặng để bạn tập trung làm việc, chỉ đánh thức khi chạm SL hoặc Đổi gác.".to_owned()
                }
            }
            VietnamRoutinePhase::AfternoonReview1510 => {
                if today_fills_cnt > 0 && eod_choice.is_none() {
                    format!(
                        "Sau ATC 15:10: Hôm nay bạn có {today_fills_cnt} lệnh khớp mới — bấm phản tư 5 giây [A/B/C] và luyện 1 ván Dojo sửa lỗi!"
                    )
                } else {
                    format!(
                        "Sau ATC 15:10: Đã xong {completed_steps_count}/{total_required_steps} mục hôm nay · Gợi ý 5 phút đánh lại 1 ván Dojo để nâng phản xạ kỷ luật!"
                    )
                }
            }
            VietnamRoutinePhase::SundayWeeklyReview => format!(
                "Tổng kết tối Chủ Nhật: Tỷ lệ kỷ luật 7 phiên gần nhất đạt {:.0}% · Hãy rà lại Danh mục thật và chọn 3–5 mã canh nền tuần mới.",
                weekly_compliance_pct.unwrap_or(100.0)
            ),
            VietnamRoutinePhase::HolidayOrOffHours => {
                if is_holiday {
                    format!(
                        "Hôm nay ({trading_date}) sàn chứng khoán Việt Nam nghỉ Lễ/Tết (`VIETNAM_HOLIDAYS_V1`) — Chuỗi kỷ luật 🔥 {} ngày của bạn được bảo toàn nguyên vẹn!",
                        prefs.current_streak_days
                    )
                } else {
                    format!(
                        "Phiên giao dịch đang nghỉ · Chuỗi kỷ luật hiện tại: 🔥 {} ngày (Kỷ lục: {} ngày).",
                        prefs.current_streak_days, prefs.best_streak_days
                    )
                }
            }
        };

        Ok(CompanionRoutineStatusDto {
            now_ict_iso: dt_ict.to_rfc3339(),
            trading_date,
            is_vn_trading_day: is_trading_day,
            is_vn_holiday: is_holiday,
            phase_code: phase.code().to_owned(),
            phase_label_vi: phase.label_vi().to_owned(),
            phase,
            suppress_non_urgent_alerts,
            urgent_override_active,
            urgent_override_reason_vi,
            nine_ball_ceiling_code: nine_ball_ceiling.to_owned(),
            guard_change_alert,
            checklist: CompanionDailyChecklistDto {
                trading_date: date_ict.format("%Y-%m-%d").to_string(),
                is_vn_trading_day: is_trading_day,
                step1_macro_9ball_done: s1_done,
                step2_portfolio_sl_done: s2_done,
                step3_top_mistake_pledge_done: s3_done,
                top_mistake_code: top_code_saved,
                top_mistake_title_vi: hint_title,
                today_new_fills_count: today_fills_cnt,
                eod_5s_choice: eod_choice,
                dojo_replay_done: dojo_done,
                suggested_dojo_replay,
                completed_steps_count,
                total_required_steps,
                day_completed,
                updated_at_ms: row_updated_ms,
            },
            prefs,
            pending_reminders,
            due_reminders,
            weekly_compliance_pct,
            coach_headline_vi,
        })
    }

    /// Marks a checklist step (`"step1"`, `"step2"`, `"step3"`, `"checkin_5s"`, `"dojo_done"`) complete
    /// and updates `Discipline Streak 🔥` across consecutive Vietnam trading days.
    pub fn record_companion_checklist_action(
        &self,
        trading_date_opt: Option<&str>,
        action_step: &str,
        eod_5s_choice: Option<&str>,
        top_mistake_code: Option<&str>,
        now_utc_ms: i64,
    ) -> MemoryResult<CompanionRoutinePrefsDto> {
        let dt_ict = utc_ms_to_ict_datetime(now_utc_ms);
        let trading_date = trading_date_opt
            .map(str::trim)
            .filter(|s| s.len() >= 10)
            .map(|s| s[..10].to_owned())
            .unwrap_or_else(|| dt_ict.date_naive().format("%Y-%m-%d").to_string());

        let conn = self.connect()?;
        let existing = conn
            .query_row(
                "SELECT step1_macro_9ball_done, step2_portfolio_sl_done, step3_top_mistake_pledge_done,
                        top_mistake_code, eod_5s_choice, dojo_replay_done, day_completed
                 FROM companion_daily_checklists WHERE trading_date = ?1",
                params![trading_date],
                |r| {
                    Ok((
                        r.get::<_, i32>(0)? != 0,
                        r.get::<_, i32>(1)? != 0,
                        r.get::<_, i32>(2)? != 0,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, i32>(5)? != 0,
                        r.get::<_, i32>(6)? != 0,
                    ))
                },
            )
            .optional()?;
        drop(conn);

        let (mut s1, mut s2, mut s3, mut saved_code, mut saved_eod, mut dojo_done, mut day_done) =
            existing.unwrap_or((false, false, false, None, None, false, false));

        if let Some(c) = top_mistake_code.filter(|s| !s.trim().is_empty()) {
            saved_code = Some(c.trim().to_owned());
        }

        match action_step.trim().to_ascii_lowercase().as_str() {
            "step1" | "macro_9ball" => s1 = true,
            "step2" | "portfolio_sl" => s2 = true,
            "step3" | "pledge" | "top_mistake_pledge" => s3 = true,
            "all_morning" => {
                s1 = true;
                s2 = true;
                s3 = true;
            }
            "checkin_5s" | "eod_5s" => {
                let norm = match eod_5s_choice
                    .unwrap_or("A_PLANNED")
                    .trim()
                    .to_ascii_uppercase()
                    .as_str()
                {
                    "B" | "B_FOMO" | "FOMO" => "B_FOMO",
                    "C" | "C_IMPULSE" | "IMPULSE" => "C_IMPULSE",
                    _ => "A_PLANNED",
                };
                saved_eod = Some(norm.to_owned());
            }
            "dojo" | "dojo_done" => {
                dojo_done = true;
            }
            _ => {}
        }

        let today_fills_cnt = self
            .load_cached_broker_transactions(Some(&trading_date), Some(&trading_date), None)
            .map(|v| {
                v.iter()
                    .filter(|t| matches!(t.order_side.as_str(), "BUY" | "SELL"))
                    .count()
            })
            .unwrap_or(0);

        let is_trading_day = NaiveDate::parse_from_str(&trading_date, "%Y-%m-%d").is_ok_and(|d| {
            is_vn_exchange_trading_day_days(days_from_civil(d.year(), d.month(), d.day()))
        });
        let qualifies_complete = if is_trading_day {
            s1 && s2 && s3 && (today_fills_cnt == 0 || saved_eod.is_some())
        } else {
            (s1 && s2 && s3) || dojo_done
        };

        let mut prefs = self.load_companion_routine_prefs()?;
        if qualifies_complete && !day_done {
            day_done = true;
            prefs = self.advance_streak_for_completed_day(&trading_date, now_utc_ms)?;
        } else if !qualifies_complete {
            day_done = false;
        }

        self.upsert_daily_checklist_row(&CompanionDailyChecklistRowSync {
            trading_date,
            step1_macro_9ball_done: s1,
            step2_portfolio_sl_done: s2,
            step3_top_mistake_pledge_done: s3,
            top_mistake_code: saved_code,
            eod_5s_choice: saved_eod,
            dojo_replay_done: dojo_done,
            day_completed: day_done,
            updated_at_ms: now_utc_ms,
        })?;

        Ok(prefs)
    }

    fn advance_streak_for_completed_day(
        &self,
        trading_date: &str,
        now_utc_ms: i64,
    ) -> MemoryResult<CompanionRoutinePrefsDto> {
        let mut prefs = self.load_companion_routine_prefs()?;
        let Ok(cur_dt) = NaiveDate::parse_from_str(trading_date, "%Y-%m-%d") else {
            return Ok(prefs);
        };
        let cur_days = days_from_civil(cur_dt.year(), cur_dt.month(), cur_dt.day());
        if !is_vn_exchange_trading_day_days(cur_days) {
            return Ok(prefs);
        }

        if prefs.last_completed_trading_date.as_deref() == Some(trading_date) {
            return Ok(prefs);
        }

        let prev_open_dt = prev_vn_trading_day_strictly_before(cur_dt);
        let prev_open_str = prev_open_dt.format("%Y-%m-%d").to_string();

        if prefs.last_completed_trading_date.as_deref() == Some(prev_open_str.as_str()) {
            prefs.current_streak_days = prefs.current_streak_days.saturating_add(1);
        } else if let Some(last_str) = &prefs.last_completed_trading_date
            && last_str.as_str() > trading_date
        {
            // Out-of-order historical backfill does not reset a newer streak
            return Ok(prefs);
        } else {
            prefs.current_streak_days = 1;
        }
        prefs.best_streak_days = prefs.best_streak_days.max(prefs.current_streak_days);
        prefs.last_completed_trading_date = Some(trading_date.to_owned());
        prefs.updated_at_ms = now_utc_ms;
        self.save_companion_routine_prefs(&prefs)?;
        Ok(prefs)
    }

    fn upsert_daily_checklist_row(&self, row: &CompanionDailyChecklistRowSync) -> MemoryResult<()> {
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO companion_daily_checklists (
                trading_date, step1_macro_9ball_done, step2_portfolio_sl_done,
                step3_top_mistake_pledge_done, top_mistake_code, eod_5s_choice,
                dojo_replay_done, day_completed, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(trading_date) DO UPDATE SET
                step1_macro_9ball_done        = excluded.step1_macro_9ball_done,
                step2_portfolio_sl_done       = excluded.step2_portfolio_sl_done,
                step3_top_mistake_pledge_done = excluded.step3_top_mistake_pledge_done,
                top_mistake_code              = COALESCE(excluded.top_mistake_code, companion_daily_checklists.top_mistake_code),
                eod_5s_choice                 = COALESCE(excluded.eod_5s_choice, companion_daily_checklists.eod_5s_choice),
                dojo_replay_done              = excluded.dojo_replay_done,
                day_completed                 = excluded.day_completed,
                updated_at_ms                 = excluded.updated_at_ms",
            params![
                row.trading_date,
                i32::from(row.step1_macro_9ball_done),
                i32::from(row.step2_portfolio_sl_done),
                i32::from(row.step3_top_mistake_pledge_done),
                row.top_mistake_code,
                row.eod_5s_choice,
                i32::from(row.dojo_replay_done),
                i32::from(row.day_completed),
                row.updated_at_ms,
            ],
        )?;
        Ok(())
    }

    fn compute_recent_checklist_compliance_pct(
        &self,
        limit_days: usize,
    ) -> MemoryResult<Option<f64>> {
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "companion_daily_checklists")? {
            return Ok(None);
        }
        let mut stmt = conn.prepare(
            "SELECT day_completed, eod_5s_choice
             FROM companion_daily_checklists
             ORDER BY trading_date DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit_days as i64], |r| {
            Ok((r.get::<_, i32>(0)? != 0, r.get::<_, Option<String>>(1)?))
        })?;
        let mut total = 0usize;
        let mut good = 0usize;
        for r in rows {
            let (done, choice) = r?;
            total += 1;
            let disciplined_choice = choice.as_deref().is_none_or(|c| c == "A_PLANNED");
            if done && disciplined_choice {
                good += 1;
            }
        }
        if total == 0 {
            Ok(None)
        } else {
            Ok(Some((good as f64 / total as f64) * 100.0))
        }
    }

    // ========================================================================
    // Natural-Language Reminder Parser & Scheduler (`UTC+7` + `VIETNAM_HOLIDAYS_V1`)
    // ========================================================================

    pub fn parse_and_schedule_natural_reminder(
        &self,
        raw_prompt: &str,
        explicit_symbol: Option<&str>,
        explicit_when_ict: Option<&str>,
        now_utc_ms: i64,
    ) -> MemoryResult<CompanionReminderItemDto> {
        let prefs = self.load_companion_routine_prefs()?;
        let mut channels = vec!["in_app".to_owned()];
        if prefs.macos_notifications_enabled {
            channels.push("macos".to_owned());
        }
        if prefs.telegram_notifications_enabled {
            channels.push("telegram".to_owned());
        }

        let parsed = parse_vietnamese_natural_reminder(
            raw_prompt,
            explicit_symbol,
            explicit_when_ict,
            now_utc_ms,
        );

        let norm_text = |s: &str| -> String {
            fold_vn_ascii(s)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let cand_title_norm = norm_text(&parsed.title);
        let cand_prompt_norm = norm_text(raw_prompt);
        let cand_core_tokens =
            canonical_reminder_action_tokens(&parsed.title, parsed.symbol.as_deref());

        // Idempotency guard: prevent duplicate `pending` rows when online `agy acp` invokes
        // `sumi_routine_and_checklist(action = "add_reminder")` after `route_companion_turn`
        // (even when the LLM paraphrases/shortens the title) or when sync/user retries.
        let pending = self.list_companion_reminders(Some("pending"), 250)?;
        if let Some(mut existing) = pending.into_iter().find(|ex| {
            if ex.scheduled_epoch_ms != parsed.scheduled_epoch_ms {
                return false;
            }
            let ex_title_norm = norm_text(&ex.title);
            let ex_prompt_norm = norm_text(&ex.source_prompt);
            let ex_core_tokens = canonical_reminder_action_tokens(&ex.title, ex.symbol.as_deref());
            let core_overlap = !cand_core_tokens.is_empty()
                && !ex_core_tokens.is_empty()
                && (cand_core_tokens.is_subset(&ex_core_tokens)
                    || ex_core_tokens.is_subset(&cand_core_tokens)
                    || cand_core_tokens.intersection(&ex_core_tokens).count() >= 2);
            let titles_match_or_overlap = ex_title_norm == cand_title_norm
                || ex_prompt_norm == cand_prompt_norm
                || core_overlap
                || (!cand_title_norm.is_empty()
                    && !ex_title_norm.is_empty()
                    && (ex_title_norm.contains(&cand_title_norm)
                        || cand_title_norm.contains(&ex_title_norm)));
            let same_price_trigger = match (ex.trigger_price_vnd, parsed.trigger_price_vnd) {
                (Some(a), Some(b)) => (a - b).abs() < 1.0,
                _ => false,
            };
            let conflicting_price_trigger = match (ex.trigger_price_vnd, parsed.trigger_price_vnd) {
                (Some(a), Some(b)) => (a - b).abs() >= 1.0,
                _ => false,
            };
            if conflicting_price_trigger {
                return false;
            }
            let same_turn_window = (now_utc_ms - ex.created_at_ms).abs() <= 120_000;
            if ex.symbol == parsed.symbol {
                titles_match_or_overlap
                    || (parsed.symbol.is_some() && (same_price_trigger || same_turn_window))
            } else if ex.symbol.is_none() || parsed.symbol.is_none() {
                titles_match_or_overlap && same_turn_window
            } else {
                false
            }
        }) {
            if (existing.symbol.is_none() && parsed.symbol.is_some())
                || (existing.trigger_price_vnd.is_none() && parsed.trigger_price_vnd.is_some())
            {
                if existing.symbol.is_none() {
                    existing.symbol = parsed.symbol;
                }
                if existing.trigger_price_vnd.is_none() {
                    existing.trigger_price_vnd = parsed.trigger_price_vnd;
                }
                let conn = self.connect()?;
                conn.execute(
                    "UPDATE companion_reminders
                     SET symbol = COALESCE(symbol, ?2),
                         trigger_price_vnd = COALESCE(trigger_price_vnd, ?3)
                     WHERE reminder_id = ?1",
                    params![
                        existing.reminder_id,
                        existing.symbol,
                        existing.trigger_price_vnd
                    ],
                )?;
            }
            return Ok(existing);
        }

        let item = CompanionReminderItemDto {
            reminder_id: format!("rem_{}", &Uuid::new_v4().simple().to_string()[..12]),
            title: parsed.title,
            symbol: parsed.symbol,
            trigger_price_vnd: parsed.trigger_price_vnd,
            scheduled_at_ict: parsed.scheduled_at_ict,
            scheduled_epoch_ms: parsed.scheduled_epoch_ms,
            recurrence: parsed.recurrence,
            channels,
            status: "pending".to_owned(),
            source_prompt: raw_prompt.trim().to_owned(),
            created_at_ms: now_utc_ms,
            fired_at_ms: None,
        };

        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO companion_reminders (
                reminder_id, title, symbol, trigger_price_vnd, scheduled_at_ict,
                scheduled_epoch_ms, recurrence, channels_json, status, source_prompt, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                item.reminder_id,
                item.title,
                item.symbol,
                item.trigger_price_vnd,
                item.scheduled_at_ict,
                item.scheduled_epoch_ms,
                item.recurrence,
                serde_json::to_string(&item.channels)?,
                item.status,
                item.source_prompt,
                item.created_at_ms,
            ],
        )?;
        Ok(item)
    }

    pub fn list_companion_reminders(
        &self,
        status_filter: Option<&str>,
        limit: usize,
    ) -> MemoryResult<Vec<CompanionReminderItemDto>> {
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "companion_reminders")? {
            return Ok(Vec::new());
        }
        let mut stmt = conn.prepare(
            "SELECT reminder_id, title, symbol, trigger_price_vnd, scheduled_at_ict,
                    scheduled_epoch_ms, recurrence, channels_json, status, source_prompt,
                    created_at_ms, fired_at_ms
             FROM companion_reminders
             WHERE (?1 IS NULL OR status = ?1)
             ORDER BY scheduled_epoch_ms ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![status_filter, limit.max(1) as i64], |r| {
            let ch_raw: String = r.get(7)?;
            let channels: Vec<String> = serde_json::from_str(&ch_raw).unwrap_or_default();
            Ok(CompanionReminderItemDto {
                reminder_id: r.get(0)?,
                title: r.get(1)?,
                symbol: r.get(2)?,
                trigger_price_vnd: r.get(3)?,
                scheduled_at_ict: r.get(4)?,
                scheduled_epoch_ms: r.get(5)?,
                recurrence: r.get(6)?,
                channels,
                status: r.get(8)?,
                source_prompt: r.get(9)?,
                created_at_ms: r.get(10)?,
                fired_at_ms: r.get(11)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Marks due reminders (`scheduled_epoch_ms <= now_utc_ms`) as `"fired"` (or advances recurring ones
    /// to the next Vietnam trading day) and returns them for macOS Notification / Telegram dispatch.
    pub fn pop_and_advance_due_reminders(
        &self,
        now_utc_ms: i64,
    ) -> MemoryResult<Vec<CompanionReminderItemDto>> {
        let due = self
            .list_companion_reminders(Some("pending"), 50)?
            .into_iter()
            .filter(|r| r.scheduled_epoch_ms <= now_utc_ms)
            .collect::<Vec<_>>();
        if due.is_empty() {
            return Ok(Vec::new());
        }

        let conn = self.connect()?;
        let off = ict_offset();
        for r in &due {
            if r.recurrence == "daily_0840" || r.recurrence == "daily_1510" {
                let cur_dt = utc_ms_to_ict_datetime(now_utc_ms).date_naive();
                let next_dt = next_vn_trading_day_on_or_after(cur_dt.succ_opt().unwrap_or(cur_dt));
                let t = if r.recurrence == "daily_0840" {
                    NaiveTime::from_hms_opt(8, 40, 0).unwrap()
                } else {
                    NaiveTime::from_hms_opt(15, 10, 0).unwrap()
                };
                let next_ndt = NaiveDateTime::new(next_dt, t);
                let next_ict = off.from_local_datetime(&next_ndt).unwrap();
                conn.execute(
                    "UPDATE companion_reminders
                     SET scheduled_at_ict = ?2, scheduled_epoch_ms = ?3, fired_at_ms = ?4
                     WHERE reminder_id = ?1",
                    params![
                        r.reminder_id,
                        next_ict.to_rfc3339(),
                        next_ict.timestamp_millis(),
                        now_utc_ms
                    ],
                )?;
            } else if r.recurrence == "sunday_2000" {
                let mut d = utc_ms_to_ict_datetime(now_utc_ms).date_naive();
                let t = NaiveTime::from_hms_opt(20, 0, 0).unwrap();
                let next_ict = loop {
                    if d.weekday() == Weekday::Sun {
                        let cand_ndt = NaiveDateTime::new(d, t);
                        let cand_ict = off.from_local_datetime(&cand_ndt).unwrap();
                        if cand_ict.timestamp_millis() > now_utc_ms {
                            break cand_ict;
                        }
                    }
                    d = d.succ_opt().unwrap_or(d);
                };
                conn.execute(
                    "UPDATE companion_reminders
                     SET scheduled_at_ict = ?2, scheduled_epoch_ms = ?3, fired_at_ms = ?4
                     WHERE reminder_id = ?1",
                    params![
                        r.reminder_id,
                        next_ict.to_rfc3339(),
                        next_ict.timestamp_millis(),
                        now_utc_ms
                    ],
                )?;
            } else {
                conn.execute(
                    "UPDATE companion_reminders
                     SET status = 'fired', fired_at_ms = ?2
                     WHERE reminder_id = ?1",
                    params![r.reminder_id, now_utc_ms],
                )?;
            }
        }
        Ok(due)
    }

    pub fn dismiss_companion_reminder(
        &self,
        reminder_id: &str,
        now_utc_ms: i64,
    ) -> MemoryResult<bool> {
        let conn = self.connect()?;
        let trimmed = reminder_id.trim();
        let existing: Option<(String, String, i64, Option<i64>)> = conn
            .query_row(
                "SELECT status, recurrence, scheduled_epoch_ms, fired_at_ms
                 FROM companion_reminders WHERE reminder_id = ?1",
                params![trimmed],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        // If a recurring reminder (`daily_0840` / `daily_1510` / `sunday_2000`) has ALREADY been popped
        // and advanced to its next future occurrence (`scheduled_epoch_ms > now_utc_ms` with `fired_at_ms` set),
        // clicking `"Đã xem"` acknowledges today's alert (`fired_at_ms = NULL`) while preserving `status = 'pending'`!
        if let Some((status, recurrence, sched_ms, Some(_))) = existing
            && status == "pending"
            && recurrence != "once"
            && sched_ms > now_utc_ms
        {
            let n = conn.execute(
                "UPDATE companion_reminders SET fired_at_ms = NULL WHERE reminder_id = ?1",
                params![trimmed],
            )?;
            return Ok(n > 0);
        }
        let n = conn.execute(
            "UPDATE companion_reminders SET status = 'dismissed', fired_at_ms = ?2 WHERE reminder_id = ?1",
            params![trimmed, now_utc_ms],
        )?;
        Ok(n > 0)
    }

    // ========================================================================
    // Lightweight Workspace Bundle Export / Merge (`0` raw broker transactions)
    // ========================================================================

    pub fn export_companion_routine_sync_payload(
        &self,
    ) -> MemoryResult<CompanionRoutineSyncPayloadV1> {
        let prefs = self.load_companion_routine_prefs()?;
        let conn = self.connect()?;
        let mut stmt = conn.prepare(
            "SELECT trading_date, step1_macro_9ball_done, step2_portfolio_sl_done,
                    step3_top_mistake_pledge_done, top_mistake_code, eod_5s_choice,
                    dojo_replay_done, day_completed, updated_at_ms
             FROM companion_daily_checklists
             ORDER BY trading_date DESC
             LIMIT 90",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(CompanionDailyChecklistRowSync {
                trading_date: r.get(0)?,
                step1_macro_9ball_done: r.get::<_, i32>(1)? != 0,
                step2_portfolio_sl_done: r.get::<_, i32>(2)? != 0,
                step3_top_mistake_pledge_done: r.get::<_, i32>(3)? != 0,
                top_mistake_code: r.get(4)?,
                eod_5s_choice: r.get(5)?,
                dojo_replay_done: r.get::<_, i32>(6)? != 0,
                day_completed: r.get::<_, i32>(7)? != 0,
                updated_at_ms: r.get(8)?,
            })
        })?;
        let mut recent_checklists = Vec::new();
        for r in rows {
            recent_checklists.push(r?);
        }
        drop(stmt);
        drop(conn);

        let reminders = self.list_companion_reminders(None, 60)?;
        Ok(CompanionRoutineSyncPayloadV1 {
            prefs: Some(prefs),
            recent_checklists,
            reminders,
        })
    }

    pub fn merge_companion_routine_sync_payload(
        &self,
        incoming: &CompanionRoutineSyncPayloadV1,
    ) -> MemoryResult<usize> {
        let mut merged = 0usize;
        if let Some(inc_p) = &incoming.prefs {
            let local_p = self.load_companion_routine_prefs()?;
            if inc_p.updated_at_ms > local_p.updated_at_ms
                || inc_p.best_streak_days > local_p.best_streak_days
            {
                let mut combined = if inc_p.updated_at_ms >= local_p.updated_at_ms {
                    inc_p.clone()
                } else {
                    local_p.clone()
                };
                combined.best_streak_days = local_p.best_streak_days.max(inc_p.best_streak_days);
                self.save_companion_routine_prefs(&combined)?;
                merged += 1;
            }
        }

        let conn = self.connect()?;
        for row in &incoming.recent_checklists {
            let local_ts: Option<i64> = conn
                .query_row(
                    "SELECT updated_at_ms FROM companion_daily_checklists WHERE trading_date = ?1",
                    params![row.trading_date],
                    |r| r.get(0),
                )
                .optional()?;
            if local_ts.is_none_or(|ts| row.updated_at_ms > ts) {
                self.upsert_daily_checklist_row(row)?;
                merged += 1;
            }
        }

        for rem in &incoming.reminders {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT status FROM companion_reminders WHERE reminder_id = ?1",
                    params![rem.reminder_id],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                conn.execute(
                    "INSERT INTO companion_reminders (
                        reminder_id, title, symbol, trigger_price_vnd, scheduled_at_ict,
                        scheduled_epoch_ms, recurrence, channels_json, status, source_prompt,
                        created_at_ms, fired_at_ms
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![
                        rem.reminder_id,
                        rem.title,
                        rem.symbol,
                        rem.trigger_price_vnd,
                        rem.scheduled_at_ict,
                        rem.scheduled_epoch_ms,
                        rem.recurrence,
                        serde_json::to_string(&rem.channels)?,
                        rem.status,
                        rem.source_prompt,
                        rem.created_at_ms,
                        rem.fired_at_ms,
                    ],
                )?;
                merged += 1;
            }
        }

        Ok(merged)
    }
}

// ============================================================================
// Targeted Dojo Campaign Selector & Natural-Language Parser
// ============================================================================

fn pick_targeted_dojo_campaign(
    campaigns: &[RealTradeCampaign],
    top_mistake_short: Option<&str>,
    seed_date: &str,
) -> Option<SuggestedDojoReplayDto> {
    let mistake_camps: Vec<&RealTradeCampaign> = campaigns
        .iter()
        .filter(|c| !c.mistake_codes.is_empty() && !c.seeded_from_opening)
        .collect();
    if mistake_camps.is_empty() {
        return None;
    }

    let preferred: Vec<&RealTradeCampaign> = if let Some(short) = top_mistake_short {
        let m: Vec<&RealTradeCampaign> = mistake_camps
            .iter()
            .copied()
            .filter(|c| c.mistake_codes.iter().any(|k| k.short_code() == short))
            .collect();
        if m.is_empty() { mistake_camps } else { m }
    } else {
        mistake_camps
    };

    // Deterministic daily rotation by civil days so each day offers a fresh personal scenario!
    let day_seed = NaiveDate::parse_from_str(seed_date, "%Y-%m-%d").map_or(0usize, |d| {
        days_from_civil(d.year(), d.month(), d.day()).unsigned_abs() as usize
    });
    let chosen = preferred[day_seed % preferred.len()];
    let primary_mistake = chosen.mistake_codes[0];

    Some(SuggestedDojoReplayDto {
        campaign_id: chosen.campaign_id.clone(),
        symbol: chosen.symbol.clone(),
        canonical_ticker: chosen.canonical_ticker.clone(),
        entry_date: chosen.entry_date.clone(),
        mistake_short_code: primary_mistake.short_code().to_owned(),
        mistake_title_vi: primary_mistake.title_vi().to_owned(),
        historical_pnl_vnd: chosen.realized_net_pnl_vnd,
        prompt_vi: format!(
            "Đánh lại mù (ẩn tên mã) tình huống ngày {} từng phạm `{}` ({:+.1} triệu VND) để luyện phản xạ kỷ luật.",
            chosen.entry_date,
            primary_mistake.short_code(),
            chosen.realized_net_pnl_vnd / 1_000_000.0
        ),
    })
}

struct ParsedNaturalReminder {
    title: String,
    symbol: Option<String>,
    trigger_price_vnd: Option<f64>,
    scheduled_at_ict: String,
    scheduled_epoch_ms: i64,
    recurrence: String,
}

fn parse_vietnamese_natural_reminder(
    raw: &str,
    explicit_symbol: Option<&str>,
    explicit_when_ict: Option<&str>,
    now_utc_ms: i64,
) -> ParsedNaturalReminder {
    let off = ict_offset();
    let now_ict = utc_ms_to_ict_datetime(now_utc_ms);
    let today = now_ict.date_naive();
    let lower = fold_vn_ascii(raw);

    // 1. Symbol extraction (supports `SSI`, `PC1`, `NT2`, `E1VFVN30`, `"mã hpg"`, `HOSE:FPT`)
    let symbol = explicit_symbol
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.split(':')
                .next_back()
                .unwrap_or(s)
                .trim()
                .to_ascii_uppercase()
        })
        .or_else(|| crate::companion_chat::extract_vn_ticker_token(raw, false));

    // 2. Price level extraction (e.g. `thủng 26`, `vượt 132.5`, `giá 28,500`)
    let mut trigger_price_vnd: Option<f64> = None;
    let words: Vec<&str> = lower.split_whitespace().collect();
    for w in words.windows(2) {
        if matches!(
            w[0],
            "thung" | "vuot" | "gia" | "moc" | "cham" | "duoi" | "tren"
        ) {
            let cleaned = w[1].replace(',', "");
            if let Ok(v) = cleaned.parse::<f64>()
                && v > 0.0
            {
                trigger_price_vnd = Some(if v < 1_000.0 { v * 1_000.0 } else { v });
                break;
            }
        }
    }

    // 3. Explicit ISO datetime override if supplied by structured tool call
    if let Some(exp) = explicit_when_ict.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(exp) {
            let ict = dt.with_timezone(&off);
            return ParsedNaturalReminder {
                title: clean_reminder_title(raw),
                symbol,
                trigger_price_vnd,
                scheduled_at_ict: ict.to_rfc3339(),
                scheduled_epoch_ms: ict.timestamp_millis(),
                recurrence: "once".to_owned(),
            };
        }
        for fmt in [
            "%Y-%m-%dT%H:%M:%S",
            "%Y-%m-%d %H:%M:%S",
            "%Y-%m-%dT%H:%M",
            "%Y-%m-%d %H:%M",
        ] {
            if let Ok(ndt) = NaiveDateTime::parse_from_str(exp, fmt)
                && let Some(ict) = off.from_local_datetime(&ndt).single()
            {
                return ParsedNaturalReminder {
                    title: clean_reminder_title(raw),
                    symbol,
                    trigger_price_vnd,
                    scheduled_at_ict: ict.to_rfc3339(),
                    scheduled_epoch_ms: ict.timestamp_millis(),
                    recurrence: "once".to_owned(),
                };
            }
        }
    }

    // 4. Parse HH:MM or HH:MM:SS (e.g. `08:45`, `08:45:00`, `15:15`, `8h45`, `15h10`)
    let mut parsed_hm: Option<(u32, u32)> = None;
    for tok in lower.split_whitespace() {
        let t = tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ':');
        let hm_pair = if let Some((h_s, rest)) = t.split_once(':') {
            let m_s = match rest.split_once(':') {
                Some((m_part, s_part)) if s_part.parse::<u32>().is_ok_and(|sec| sec <= 59) => {
                    m_part
                }
                Some(_) => continue,
                None => rest,
            };
            Some((h_s, m_s))
        } else {
            t.split_once('h')
        };
        if let Some((h_s, m_s)) = hm_pair
            && let Ok(mut h) = h_s.parse::<u32>()
            && let Ok(m) = if m_s.is_empty() {
                Ok(0)
            } else {
                m_s.parse::<u32>()
            }
            && h <= 23
            && m <= 59
        {
            let raw_lc = raw.to_lowercase();
            let is_evening = !lower.contains("sang")
                && (raw_lc.contains("tối")
                    || lower.contains("buoi toi")
                    || lower.contains("toi nay")
                    || lower.contains("toi mai")
                    || lower.contains("toi chu nhat"));
            if h < 12 && ((lower.contains("chieu") && !lower.contains("sang")) || is_evening) {
                h += 12;
            }
            parsed_hm = Some((h, m));
            break;
        }
    }

    let raw_lc = raw.to_lowercase();
    let is_evening_default = !lower.contains("sang")
        && (raw_lc.contains("tối")
            || lower.contains("buoi toi")
            || lower.contains("toi nay")
            || lower.contains("toi mai")
            || lower.contains("chu nhat"));
    let default_hm = if lower.contains("chieu") || lower.contains("atc") {
        (15, 10)
    } else if is_evening_default {
        (20, 0)
    } else {
        (8, 40)
    };
    let (hour, minute) = parsed_hm.unwrap_or(default_hm);

    // 5. Parse target civil date (respecting `VIETNAM_HOLIDAYS_V1` for `"mai"` / `"phien toi"`)
    let target_weekday = if lower.contains("thu hai") || lower.contains("thu 2") {
        Some(Weekday::Mon)
    } else if lower.contains("thu ba") || lower.contains("thu 3") {
        Some(Weekday::Tue)
    } else if lower.contains("thu tu") || lower.contains("thu 4") {
        Some(Weekday::Wed)
    } else if lower.contains("thu nam") || lower.contains("thu 5") {
        Some(Weekday::Thu)
    } else if lower.contains("thu sau") || lower.contains("thu 6") {
        Some(Weekday::Fri)
    } else if lower.contains("chu nhat") {
        Some(Weekday::Sun)
    } else {
        None
    };

    let target_date = if let Some(wd) = target_weekday {
        let mut d = today;
        for step in 0..8 {
            if d.weekday() == wd {
                let candidate_ndt =
                    NaiveDateTime::new(d, NaiveTime::from_hms_opt(hour, minute, 0).unwrap());
                let cand_ict = off.from_local_datetime(&candidate_ndt).unwrap();
                if step > 0 || cand_ict.timestamp_millis() > now_utc_ms {
                    break;
                }
            }
            d = d.succ_opt().unwrap_or(d);
        }
        if wd != Weekday::Sun {
            next_vn_trading_day_on_or_after(d)
        } else {
            d
        }
    } else if lower.contains("mai") || lower.contains("phien toi") {
        next_vn_trading_day_on_or_after(today.succ_opt().unwrap_or(today))
    } else {
        let cand_ndt = NaiveDateTime::new(today, NaiveTime::from_hms_opt(hour, minute, 0).unwrap());
        let cand_ict = off.from_local_datetime(&cand_ndt).unwrap();
        if cand_ict.timestamp_millis() > now_utc_ms
            && is_vn_exchange_trading_day_days(days_from_civil(
                today.year(),
                today.month(),
                today.day(),
            ))
        {
            today
        } else {
            next_vn_trading_day_on_or_after(today.succ_opt().unwrap_or(today))
        }
    };

    let recurrence = if lower.contains("moi sang") || lower.contains("hang sang") {
        "daily_0840".to_owned()
    } else if lower.contains("moi chieu") || lower.contains("hang ngay") {
        "daily_1510".to_owned()
    } else if lower.contains("moi chu nhat")
        || lower.contains("moi toi chu nhat")
        || lower.contains("chu nhat hang tuan")
        || (lower.contains("hang tuan") && target_weekday == Some(Weekday::Sun))
    {
        "sunday_2000".to_owned()
    } else {
        "once".to_owned()
    };

    let ndt = NaiveDateTime::new(
        target_date,
        NaiveTime::from_hms_opt(hour, minute, 0).unwrap(),
    );
    let ict_dt = off.from_local_datetime(&ndt).unwrap();

    ParsedNaturalReminder {
        title: clean_reminder_title(raw),
        symbol,
        trigger_price_vnd,
        scheduled_at_ict: ict_dt.to_rfc3339(),
        scheduled_epoch_ms: ict_dt.timestamp_millis(),
        recurrence,
    }
}

fn clean_reminder_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "Nhắc kiểm tra kế hoạch kỷ luật Sumi".to_owned()
    } else {
        trimmed.chars().take(180).collect()
    }
}

fn canonical_reminder_action_tokens(
    raw: &str,
    symbol: Option<&str>,
) -> std::collections::BTreeSet<String> {
    let sym_lc = symbol
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let folded = fold_vn_ascii(raw);
    folded
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '+')
        .filter(|tok| {
            if tok.len() < 2 {
                return false;
            }
            if tok.chars().all(|c| c.is_ascii_digit()) {
                return false;
            }
            if sym_lc.as_deref() == Some(*tok) {
                return false;
            }
            !matches!(
                *tok,
                "nhac"
                    | "toi"
                    | "minh"
                    | "ban"
                    | "giup"
                    | "dum"
                    | "dat"
                    | "len"
                    | "lich"
                    | "hen"
                    | "gio"
                    | "sang"
                    | "chieu"
                    | "buoi"
                    | "nay"
                    | "mai"
                    | "phien"
                    | "thu"
                    | "hai"
                    | "ba"
                    | "tu"
                    | "nam"
                    | "sau"
                    | "bay"
                    | "chu"
                    | "nhat"
                    | "luc"
                    | "vao"
                    | "ma"
                    | "co"
                    | "phieu"
                    | "lai"
                    | "khi"
                    | "hose"
                    | "hnx"
                    | "upcom"
            )
        })
        .map(str::to_owned)
        .collect()
}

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
    let _ = civil_from_days(0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vietnam_holidays_v1_preserves_discipline_streak_across_tet_and_weekends_and_respects_calm_mode()
     {
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();
        let off = ict_offset();

        // Friday `2026-02-13` (last open trading day before 2026 Tết Bính Ngọ `2026-02-16..2026-02-20`)
        let fri_ms = off
            .with_ymd_and_hms(2026, 2, 13, 8, 45, 0)
            .unwrap()
            .timestamp_millis();
        let p1 = store
            .record_companion_checklist_action(
                Some("2026-02-13"),
                "all_morning",
                None,
                Some("M02"),
                fri_ms,
            )
            .unwrap();
        assert_eq!(p1.current_streak_days, 1);

        // During Tết holiday `2026-02-17 08:45 ICT`: MUST recognize `is_vn_holiday == true` and NOT nag morning phase!
        let tet_ms = off
            .with_ymd_and_hms(2026, 2, 17, 8, 45, 0)
            .unwrap()
            .timestamp_millis();
        let tet_status = store
            .evaluate_companion_routine_status(tet_ms, "2/3", false, 0, None, &[], false)
            .unwrap();
        assert!(tet_status.is_vn_holiday);
        assert!(!tet_status.is_vn_trading_day);
        assert_eq!(tet_status.phase, VietnamRoutinePhase::HolidayOrOffHours);

        // First trading day AFTER Tết + weekend is Monday `2026-02-23` -> completing it MUST advance streak `1 -> 2`!
        let post_tet_mon_ms = off
            .with_ymd_and_hms(2026, 2, 23, 8, 45, 0)
            .unwrap()
            .timestamp_millis();
        let p2 = store
            .record_companion_checklist_action(
                Some("2026-02-23"),
                "all_morning",
                None,
                Some("M02"),
                post_tet_mon_ms,
            )
            .unwrap();
        assert_eq!(
            p2.current_streak_days, 2,
            "9-day Tết + weekend break MUST NOT break Discipline Streak!"
        );

        // Intraday `10:30 ICT` on `2026-02-23`: Calm Mode suppresses noise when no SL breach / Guard Change
        let intraday_ms = off
            .with_ymd_and_hms(2026, 2, 23, 10, 30, 0)
            .unwrap()
            .timestamp_millis();
        let calm = store
            .evaluate_companion_routine_status(intraday_ms, "2/3", false, 0, None, &[], true)
            .unwrap();
        assert_eq!(calm.phase, VietnamRoutinePhase::IntradayCalmMode);
        assert!(calm.suppress_non_urgent_alerts);

        // If `guard_change_alert == true`, Calm Mode immediately wakes up!
        let wake = store
            .evaluate_companion_routine_status(intraday_ms, "0/3", true, 0, None, &[], true)
            .unwrap();
        assert!(!wake.suppress_non_urgent_alerts);
        assert!(wake.urgent_override_active);
    }

    #[test]
    fn natural_language_reminder_extracts_symbol_price_and_skips_vn_holidays() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();
        let off = ict_offset();

        // Ask on Friday `2026-02-13 16:00 ICT`: "Sáng mai 08:45 nhắc tôi hạ 1/2 mã SSI nếu thủng 26"
        // Since Sat/Sun + Tết `16..20/02` + Sat/Sun `21..22/02` are closed, `"sáng mai"` (next open morning) MUST land on `2026-02-23T08:45:00+07:00`!
        let now_ms = off
            .with_ymd_and_hms(2026, 2, 13, 16, 0, 0)
            .unwrap()
            .timestamp_millis();
        let rem = store
            .parse_and_schedule_natural_reminder(
                "Sáng mai 08:45 nhắc tôi hạ 1/2 mã SSI nếu thủng 26",
                None,
                None,
                now_ms,
            )
            .unwrap();
        assert_eq!(rem.symbol.as_deref(), Some("SSI"));
        assert_eq!(rem.trigger_price_vnd, Some(26_000.0));
        assert!(
            rem.scheduled_at_ict.starts_with("2026-02-23T08:45:00"),
            "Expected next open VN session 2026-02-23T08:45:00, got {}",
            rem.scheduled_at_ict
        );
    }

    #[test]
    fn b10_dojo_done_alone_on_trading_day_never_creates_1_of_3_streak_contradiction_and_sunday_2000_advances_weekly()
     {
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();
        let off = ict_offset();

        // 1. Open trading Monday `2026-12-07 15:30 ICT`: auto-tick Step 1 + `dojo_done` alone MUST NOT mark `day_completed` (`1/3`)!
        let mon_ms = off
            .with_ymd_and_hms(2026, 12, 7, 15, 30, 0)
            .unwrap()
            .timestamp_millis();
        let _ = store
            .evaluate_companion_routine_status(mon_ms, "2/3", false, 0, None, &[], false)
            .unwrap();
        let prefs_after_dojo = store
            .record_companion_checklist_action(Some("2026-12-07"), "dojo_done", None, None, mon_ms)
            .unwrap();
        assert_eq!(
            prefs_after_dojo.current_streak_days, 0,
            "Dojo alone on a trading day with Checklist 1/3 must NOT prematurely advance streak!"
        );
        let st_partial = store
            .evaluate_companion_routine_status(mon_ms, "2/3", false, 0, None, &[], false)
            .unwrap();
        assert_eq!(st_partial.checklist.completed_steps_count, 1);
        assert_eq!(st_partial.checklist.total_required_steps, 3);
        assert!(!st_partial.checklist.day_completed);

        // Once Step 2 & Step 3 are also completed (`3/3`), `day_completed` becomes true and streak advances to 1!
        let _ = store
            .record_companion_checklist_action(Some("2026-12-07"), "step2", None, None, mon_ms + 1)
            .unwrap();
        let prefs_full = store
            .record_companion_checklist_action(Some("2026-12-07"), "step3", None, None, mon_ms + 2)
            .unwrap();
        assert_eq!(prefs_full.current_streak_days, 1);
        let st_full = store
            .evaluate_companion_routine_status(mon_ms + 3, "2/3", false, 0, None, &[], false)
            .unwrap();
        assert_eq!(st_full.checklist.completed_steps_count, 3);
        assert!(st_full.checklist.day_completed);

        // 2. Recurring `sunday_2000` reminder popped at Sunday `2026-12-06 20:05 ICT` MUST advance to next Sunday `2026-12-13T20:00:00+07:00`!
        let sun_before_ms = off
            .with_ymd_and_hms(2026, 12, 6, 19, 0, 0)
            .unwrap()
            .timestamp_millis();
        let sun_rem = store
            .parse_and_schedule_natural_reminder(
                "Chủ nhật hàng tuần 20:00 nhắc tôi tổng kết tuần và chọn mã canh nền",
                None,
                None,
                sun_before_ms,
            )
            .unwrap();
        assert_eq!(sun_rem.recurrence, "sunday_2000");
        assert!(sun_rem.scheduled_at_ict.starts_with("2026-12-06T20:00:00"));

        let sun_fire_ms = off
            .with_ymd_and_hms(2026, 12, 6, 20, 5, 0)
            .unwrap()
            .timestamp_millis();
        let popped = store.pop_and_advance_due_reminders(sun_fire_ms).unwrap();
        assert_eq!(popped.len(), 1);
        assert_eq!(popped[0].reminder_id, sun_rem.reminder_id);

        let pending_after = store.list_companion_reminders(Some("pending"), 10).unwrap();
        assert_eq!(pending_after.len(), 1);
        assert_eq!(pending_after[0].status, "pending");
        assert!(
            pending_after[0]
                .scheduled_at_ict
                .starts_with("2026-12-13T20:00:00"),
            "sunday_2000 reminder must advance to next Sunday 2026-12-13T20:00:00+07:00, got {}",
            pending_after[0].scheduled_at_ict
        );

        // 3. `[B10.3]`: Immediately after pop, subsequent `evaluate_companion_routine_status` polls MUST still retain
        //    the unacknowledged fired reminder in `due_reminders` (until user clicks `"Đã xem"`), AND clicking `"Đã xem"`
        //    on an already-advanced recurring `sunday_2000` reminder MUST clear the due banner WITHOUT killing next Sunday's schedule!
        let st_poll_2 = store
            .evaluate_companion_routine_status(
                sun_fire_ms + 30_000,
                "2/3",
                false,
                0,
                None,
                &[],
                false,
            )
            .unwrap();
        assert!(
            st_poll_2
                .due_reminders
                .iter()
                .any(|r| r.reminder_id == sun_rem.reminder_id),
            "Subsequent refreshCompanionData polls must keep unacknowledged fired due reminder visible in banner!"
        );
        assert!(
            store
                .dismiss_companion_reminder(&sun_rem.reminder_id, sun_fire_ms + 45_000)
                .unwrap()
        );
        let st_after_ack = store
            .evaluate_companion_routine_status(
                sun_fire_ms + 60_000,
                "2/3",
                false,
                0,
                None,
                &[],
                false,
            )
            .unwrap();
        assert!(
            !st_after_ack
                .due_reminders
                .iter()
                .any(|r| r.reminder_id == sun_rem.reminder_id),
            "Acknowledged due reminder must disappear from due_reminders banner!"
        );
        let pending_still_alive = store.list_companion_reminders(Some("pending"), 10).unwrap();
        assert_eq!(
            pending_still_alive.len(),
            1,
            "Clicking 'Đã xem' on fired recurring sunday_2000 reminder MUST preserve pending schedule for next Sunday!"
        );
        assert!(
            pending_still_alive[0]
                .scheduled_at_ict
                .starts_with("2026-12-13T20:00:00")
        );
    }
}
