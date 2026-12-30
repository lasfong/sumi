use serde::Serialize;
use thiserror::Error;

fn clean_validation_message_vi(raw: &str) -> String {
    let mut s = raw.trim();
    for prefix in ["validation error:", "agent_memory_validation_error:"] {
        if let Some(rest) = s
            .get(..prefix.len())
            .filter(|head| head.eq_ignore_ascii_case(prefix))
            .and_then(|_| s.get(prefix.len()..))
        {
            s = rest.trim();
        }
    }
    if let Some(rest) = s.strip_prefix("agent_memory_wfo_gate_rejected:") {
        return format!("Chưa đạt cổng kiểm định WFO: {}", rest.trim());
    }
    if let Some(rest) = s.strip_prefix("agent_memory_constitution_violation:") {
        return format!("Vi phạm quy tắc Hiến pháp Sumi: {}", rest.trim());
    }
    if let Some(rest) = s.strip_prefix("agent_memory_not_found:") {
        return format_not_found_vi(rest.trim());
    }
    match s {
        "" => "Lỗi kiểm tra dữ liệu đầu vào".to_owned(),
        "forward pagination requires timestamp" => {
            "Phân trang tiến yêu cầu mốc thời gian".to_owned()
        }
        "backward pagination requires timestamp" => {
            "Phân trang lùi yêu cầu mốc thời gian".to_owned()
        }
        other => other.to_owned(),
    }
}

fn format_not_found_vi(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        "Không tìm thấy dữ liệu yêu cầu".to_owned()
    } else if s.starts_with("Không tìm thấy") || s.starts_with("Chưa có") || s.starts_with("Phiên ")
    {
        s.to_owned()
    } else {
        format!("Không tìm thấy: {s}")
    }
}

fn format_internal_error_vi(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        "Lỗi xử lý hệ thống nội bộ".to_owned()
    } else if s.starts_with("Lỗi ") || s.starts_with("Không thể ") {
        s.to_owned()
    } else {
        format!("Lỗi hệ thống: {s}")
    }
}

#[derive(Debug, Error)]
pub enum DesktopError {
    #[error("Lỗi dữ liệu thị trường: {0}")]
    Data(#[from] sumi_data::DataError),

    #[error("Lỗi cơ sở dữ liệu cục bộ: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("Lỗi định dạng dữ liệu: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("Lỗi đọc/ghi tệp: {0}")]
    Io(#[from] std::io::Error),

    #[error("{}", clean_validation_message_vi(.0))]
    Validation(String),

    #[error("{}", format_not_found_vi(.0))]
    NotFound(String),

    #[error("{}", format_internal_error_vi(.0))]
    Internal(String),
}

pub type DesktopResult<T> = std::result::Result<T, DesktopError>;

impl Serialize for DesktopError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p2_07_desktop_error_formats_clean_vietnamese_without_raw_english_prefixes() {
        let val_err = DesktopError::Validation("Lệnh LO yêu cầu nhập giá đặt".to_owned());
        assert_eq!(val_err.to_string(), "Lệnh LO yêu cầu nhập giá đặt");
        assert!(!val_err.to_string().contains("validation error"));
        assert_eq!(
            serde_json::to_string(&val_err).unwrap(),
            "\"Lệnh LO yêu cầu nhập giá đặt\""
        );

        let wfo_err = DesktopError::Validation(
            "agent_memory_wfo_gate_rejected: WFO requires N >= 30 trades".to_owned(),
        );
        assert!(
            wfo_err
                .to_string()
                .starts_with("Chưa đạt cổng kiểm định WFO:")
        );
        assert!(!wfo_err.to_string().contains("agent_memory_"));

        let nf_already_vi =
            DesktopError::NotFound("Không tìm thấy phiên Bar Replay đã lưu".to_owned());
        assert_eq!(
            nf_already_vi.to_string(),
            "Không tìm thấy phiên Bar Replay đã lưu"
        );

        let nf_code = DesktopError::NotFound("HOSE:XYZ".to_owned());
        assert_eq!(nf_code.to_string(), "Không tìm thấy: HOSE:XYZ");

        let int_err = DesktopError::Internal("Không thể mở cửa sổ mới".to_owned());
        assert_eq!(int_err.to_string(), "Không thể mở cửa sổ mới");
        assert!(!int_err.to_string().contains("internal error"));
    }
}
