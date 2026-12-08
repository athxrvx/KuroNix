// Small time helpers. No chrono: civil dates are derived from the Unix epoch
// with Howard Hinnant's algorithm and the local UTC offset is read once from
// `date +%z`.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_secs() as i64)
        .unwrap_or(0)
}

fn local_offset_seconds() -> i64 {
    static OFFSET: OnceLock<i64> = OnceLock::new();
    *OFFSET.get_or_init(|| {
        if let Ok(output) = std::process::Command::new("date").arg("+%z").output() {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if text.len() == 5 {
                    let sign = if text.starts_with('-') { -1 } else { 1 };
                    let hours: i64 = text[1..3].parse().unwrap_or(0);
                    let minutes: i64 = text[3..5].parse().unwrap_or(0);
                    return sign * (hours * 3600 + minutes * 60);
                }
            }
        }
        0
    })
}

/// Convert a Unix timestamp into `YYYY-MM-DD HH:MM:SS` in local time.
pub fn format_epoch(epoch: i64) -> String {
    let local = epoch + local_offset_seconds();
    let days = local.div_euclid(86_400);
    let seconds = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
}

pub fn format_clock(epoch: i64) -> String {
    let local = epoch + local_offset_seconds();
    let seconds = local.rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", seconds / 3600, (seconds % 3600) / 60, seconds % 60)
}

pub fn format_duration(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds:02}s")
    } else if seconds < 3600 {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    } else {
        format!("{:02}:{:02}:{:02}", seconds / 3600, (seconds % 3600) / 60, seconds % 60)
    }
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d)
}
