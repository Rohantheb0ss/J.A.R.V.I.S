use super::{Fault, INVALID, Result, calendar};
use crate::{
    automation::schedule,
    permissions::{calendar as system_time, wall_candidates},
};
use windows_sys::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation,
};

pub(super) const ZONE: Fault = Fault(
    "google_timezone",
    "Use a supported IANA zone such as Asia/Dubai, UTC or America/Toronto. An explicit local offset must match that zone. Z identifies an absolute UTC instant.",
);
pub(super) fn rules(name: &str) -> Result<DYNAMIC_TIME_ZONE_INFORMATION> {
    // Keep the mapping explicit. Never assume the machine's zone or a fixed DST offset.
    let windows = match name {
        "UTC" | "Etc/UTC" => "UTC",
        "Asia/Dubai" => "Arabian Standard Time",
        "Asia/Kolkata" => "India Standard Time",
        "Asia/Singapore" => "Singapore Standard Time",
        "Asia/Tokyo" => "Tokyo Standard Time",
        "Europe/London" => "GMT Standard Time",
        "Europe/Berlin" | "Europe/Rome" => "W. Europe Standard Time",
        "Europe/Paris" => "Romance Standard Time",
        "America/Toronto" | "America/New_York" => "Eastern Standard Time",
        "America/Chicago" | "America/Winnipeg" => "Central Standard Time",
        "America/Denver" | "America/Edmonton" => "Mountain Standard Time",
        "America/Los_Angeles" | "America/Vancouver" => "Pacific Standard Time",
        "Australia/Sydney" => "AUS Eastern Standard Time",
        _ => return Err(ZONE),
    };
    let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
    for i in 0..512 {
        if unsafe { EnumDynamicTimeZoneInformation(i, &mut zone) } != 0 {
            break;
        }
        // Windows terminates the key but can leave data after the NUL in the reused buffer.
        if zone
            .TimeZoneKeyName
            .iter()
            .copied()
            .take_while(|&unit| unit != 0)
            .eq(windows.encode_utf16())
        {
            return Ok(zone);
        }
    }
    Err(ZONE)
}

pub(super) fn resolve(text: &str, zone: &DYNAMIC_TIME_ZONE_INFORMATION) -> Result<String> {
    if text.ends_with('Z') {
        return calendar::Instant::parse(text).ok_or(INVALID)?.in_zone(zone);
    }
    let local = text.get(..19).ok_or(INVALID)?;
    let seconds = schedule::parse_utc(&format!("{local}Z")).map_err(|_| INVALID)?;
    let wall = system_time((seconds + 11_644_473_600) * 10_000_000).ok_or(ZONE)?;
    let mut valid = wall_candidates(zone, wall).ok_or(ZONE)?;
    valid.dedup();
    if valid.is_empty() {
        return Err(Fault(
            "google_nonexistent_time",
            "This wall time is skipped by a clock change. Select another time.",
        ));
    }
    if text.len() == 19 && valid.len() > 1 {
        return Err(Fault(
            "google_ambiguous_time",
            "Repeated local time. Specify which UTC offset the user intends.",
        ));
    }
    if text.len() == 19 {
        let delta = seconds as i64 - valid[0] as i64;
        let minutes = delta.unsigned_abs() / 60;
        return Ok(format!(
            "{local}{}{:02}:{:02}",
            if delta < 0 { "-" } else { "+" },
            minutes / 60,
            minutes % 60
        ));
    }
    let instant = calendar::Instant::parse(text).ok_or(INVALID)?;
    if !valid.iter().any(|s| schedule::utc(*s) == instant.utc()) {
        return Err(ZONE);
    }
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn google_dst_rejects_skips_and_requires_a_fold_offset() {
        let eastern = rules("America/Toronto").unwrap();
        assert_eq!(
            resolve("2026-03-08T02:30:00", &eastern).unwrap_err().0,
            "google_nonexistent_time"
        );
        assert_eq!(
            resolve("2026-11-01T01:30:00", &eastern).unwrap_err().0,
            "google_ambiguous_time"
        );
        for offset in ["-04:00", "-05:00"] {
            assert!(resolve(&format!("2026-11-01T01:30:00{offset}"), &eastern).is_ok());
        }
        assert!(resolve("2026-07-10T10:00:00-05:00", &eastern).is_err());
        assert_eq!(
            resolve("2026-07-10T10:00:00", &rules("Asia/Dubai").unwrap()).unwrap(),
            "2026-07-10T10:00:00+04:00"
        );
    }

    #[test]
    fn google_timezone_preserves_utc_instants_and_explicit_local_offsets() {
        let dubai = rules("Asia/Dubai").unwrap();
        assert_eq!(
            resolve("2026-12-17T06:00:00Z", &dubai).unwrap(),
            "2026-12-17T10:00:00+04:00"
        );
        assert_eq!(
            resolve("2026-12-17T10:00:00+04:00", &dubai).unwrap(),
            "2026-12-17T10:00:00+04:00"
        );
        assert!(resolve("2026-12-17T10:00:00+01:00", &dubai).is_err());
    }
}
