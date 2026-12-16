//! 設定檔：%APPDATA%\WinTimer\settings.json。缺少的欄位使用內建值。

use std::path::PathBuf;

use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

/// 項目名稱的字數上限。
pub const NAME_MAX: usize = 8;

/// 內建起始時間：2008/11/18 08:30。
pub fn default_start() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2008, 11, 18).unwrap().and_hms_opt(8, 30, 0).unwrap()
}

/// 內建截止時間：2031/04/24 17:30。
pub fn default_end() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2031, 4, 24).unwrap().and_hms_opt(17, 30, 0).unwrap()
}

/// 去掉前後空白，並截到 [`NAME_MAX`] 個字。
pub fn clamp_name(s: &str) -> String {
    s.trim().chars().take(NAME_MAX).collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 是否顯示「已經過」的標題列（標籤、項目名稱、日期）。
    pub show_title_elapsed: bool,
    /// 是否顯示「倒數」的標題列。
    pub show_title_countdown: bool,
    /// 「已經過」的項目名稱，可空白。
    pub name_elapsed: String,
    /// 「倒數」的項目名稱，可空白。
    pub name_countdown: String,
    /// 起始時間（已經過從這裡開始算）。
    pub start: NaiveDateTime,
    /// 截止時間（倒數到這裡）。
    pub end: NaiveDateTime,
    /// 釘選在最上層。
    pub topmost: bool,
    /// 小工具左上角的螢幕座標；沒有時放在主螢幕右上角。
    pub x: Option<i32>,
    pub y: Option<i32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            show_title_elapsed: false,
            show_title_countdown: false,
            name_elapsed: String::new(),
            name_countdown: String::new(),
            start: default_start(),
            end: default_end(),
            topmost: false,
            x: None,
            y: None,
        }
    }
}

impl Settings {
    fn path() -> Option<PathBuf> {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("WinTimer").join("settings.json"))
    }

    /// 讀取設定檔；檔案不存在或內容有誤時使用內建值。
    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|text| Self::from_json(&text))
            .unwrap_or_default()
    }

    fn from_json(text: &str) -> Self {
        serde_json::from_str::<Self>(text).map(Self::normalized).unwrap_or_default()
    }

    fn normalized(mut self) -> Self {
        self.name_elapsed = clamp_name(&self.name_elapsed);
        self.name_countdown = clamp_name(&self.name_countdown);
        self.start = crate::timecalc::truncate_to_minute(self.start);
        self.end = crate::timecalc::truncate_to_minute(self.end);
        self
    }

    /// 寫入設定檔（先寫暫存檔再換名，避免寫到一半損毀）。
    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "找不到 APPDATA"))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, &path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_use_built_in_values() {
        let s = Settings::from_json("{}");
        assert_eq!(s, Settings::default());
        assert!(!s.show_title_elapsed && !s.show_title_countdown);
        assert_eq!(s.start, default_start());
        assert_eq!(s.end, default_end());
    }

    #[test]
    fn broken_file_falls_back_to_defaults() {
        assert_eq!(Settings::from_json("not json"), Settings::default());
    }

    #[test]
    fn round_trip_and_name_limit() {
        let s = Settings {
            name_elapsed: "  一二三四五六七八九十  ".into(),
            name_countdown: "退休".into(),
            show_title_countdown: true,
            ..Settings::default()
        };
        let back = Settings::from_json(&serde_json::to_string(&s).unwrap());
        assert_eq!(back.name_elapsed, "一二三四五六七八");
        assert_eq!(back.name_countdown, "退休");
        assert!(back.show_title_countdown);
    }
}
