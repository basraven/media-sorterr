use chrono::{Datelike, NaiveDate, NaiveDateTime};
use std::sync::LazyLock;

struct Pattern {
    regex: regex::Regex,
    /// Groups: (date: y,m,d), (time: h,m,s) as group indices (1-based).
    date_groups: [usize; 3],
    time_groups: [usize; 3],
}

static PATTERNS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    vec![
        // PXL_20260625_090827123.jpg, 20260625_090827.jpg, IMG_20260625_090827.jpg
        Pattern {
            regex: regex::Regex::new(
                r"(?i)^(?:PXL_|IMG[_-]?|VID[_-]?|MVIMG[_-]?)?(\d{4})(\d{2})(\d{2})[_-](\d{2})(\d{2})(\d{2})",
            )
            .unwrap(),
            date_groups: [1, 2, 3],
            time_groups: [4, 5, 6],
        },
        // Screenshot_2026-06-25-09-08-27.png
        Pattern {
            regex: regex::Regex::new(
                r"(?i)^screenshot[ _-](\d{4})-(\d{2})-(\d{2})[ _T-](\d{2})[.:-](\d{2})[.:-](\d{2})",
            )
            .unwrap(),
            date_groups: [1, 2, 3],
            time_groups: [4, 5, 6],
        },
        // 2026-06-25 09.08.27.jpg / 2026-06-25T09:08:27.jpg
        Pattern {
            regex: regex::Regex::new(
                r"^(\d{4})-(\d{2})-(\d{2})[ _T](\d{2})[.:-](\d{2})[.:-](\d{2})",
            )
            .unwrap(),
            date_groups: [1, 2, 3],
            time_groups: [4, 5, 6],
        },
        // IMG-20260625-090827.jpg (some Android exports)
        Pattern {
            regex: regex::Regex::new(
                r"(?i)^(?:IMG|VID)-(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})",
            )
            .unwrap(),
            date_groups: [1, 2, 3],
            time_groups: [4, 5, 6],
        },
    ]
});

/// Parse a timestamp embedded in a camera/phone/screenshot filename. The value is
/// local wall-clock time as recorded by the device.
pub fn parse_filename_time(filename: &str) -> Option<NaiveDateTime> {
    let stem = std::path::Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    for pattern in PATTERNS.iter() {
        let Some(caps) = pattern.regex.captures(stem) else {
            continue;
        };
        let get = |idx: usize| -> Option<u32> { caps.get(idx)?.as_str().parse().ok() };
        let (Some(year), Some(month), Some(day)) = (
            get(pattern.date_groups[0]),
            get(pattern.date_groups[1]),
            get(pattern.date_groups[2]),
        ) else {
            continue;
        };
        let (Some(hour), Some(minute), Some(second)) = (
            get(pattern.time_groups[0]),
            get(pattern.time_groups[1]),
            get(pattern.time_groups[2]),
        ) else {
            continue;
        };
        let Some(date) = NaiveDate::from_ymd_opt(year as i32, month, day) else {
            continue;
        };
        if let Some(dt) = date.and_hms_opt(hour, minute, second) {
            // Reject implausible camera dates.
            if (1990..=2100).contains(&year) {
                return Some(dt);
            }
        }
    }
    None
}

static DATE_ONLY_PATTERNS: LazyLock<Vec<regex::Regex>> = LazyLock::new(|| {
    vec![
        // WhatsApp: VID-20250405-WA0006.mp4, IMG-20250405-WA0001.jpg
        regex::Regex::new(r"(?i)^(?:VID|IMG)-(\d{8})-WA\d+").unwrap(),
        // VID_20250405_anything.mp4 without a usable time component
        regex::Regex::new(r"(?i)^(?:VID|IMG)[-_](\d{8})(?:[-_].*)?$").unwrap(),
    ]
});

/// Parse a date-only filename (e.g. WhatsApp exports). Returns local noon so the
/// item still lands on the right day without pretending to know the time.
pub fn parse_filename_date(filename: &str) -> Option<NaiveDate> {
    let stem = std::path::Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    for pattern in DATE_ONLY_PATTERNS.iter() {
        let Some(caps) = pattern.captures(stem) else {
            continue;
        };
        let raw = caps.get(1)?.as_str();
        let date = NaiveDate::parse_from_str(raw, "%Y%m%d").ok()?;
        if (1990..=2100).contains(&date.year()) {
            return Some(date);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_android_and_pixel_names() {
        assert_eq!(
            parse_filename_time("20260625_090827.jpg")
                .unwrap()
                .to_string(),
            "2026-06-25 09:08:27"
        );
        assert_eq!(
            parse_filename_time("PXL_20260625_090827123.mp4")
                .unwrap()
                .to_string(),
            "2026-06-25 09:08:27"
        );
        assert_eq!(
            parse_filename_time("IMG_20260625_090827(0).jpg")
                .unwrap()
                .to_string(),
            "2026-06-25 09:08:27"
        );
        assert_eq!(
            parse_filename_time("Screenshot_2026-06-25-09-08-27.png")
                .unwrap()
                .to_string(),
            "2026-06-25 09:08:27"
        );
        assert!(parse_filename_time("holiday.jpg").is_none());
        assert!(parse_filename_time("20261340_990000.jpg").is_none());
    }

    #[test]
    fn parses_whatsapp_date_only_names() {
        assert_eq!(
            parse_filename_date("VID-20250405-WA0006.mp4")
                .unwrap()
                .to_string(),
            "2025-04-05"
        );
        assert_eq!(
            parse_filename_date("IMG_20260210_extra.jpg")
                .unwrap()
                .to_string(),
            "2026-02-10"
        );
        assert!(parse_filename_date("holiday.jpg").is_none());
    }
}
