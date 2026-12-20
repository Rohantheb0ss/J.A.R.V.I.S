//! Intersect proposed windows with one fully covered FreeBusy snapshot.
use super::super::zone;
use super::*;
use crate::permissions::{calendar, local, ticks};
use windows_sys::Win32::System::Time::DYNAMIC_TIME_ZONE_INFORMATION;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    start_time: String,
    end_time: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    windows: Vec<Proposal>,
    duration_minutes: Option<u64>,
    buffer_minutes: Option<u64>,
    max_results: Option<usize>,
    calendar_id: Option<String>,
    time_zone: Option<String>,
}

pub(in crate::google::workspace) struct Slots {
    coverage: Window,
    windows: Vec<(u64, u64)>,
    duration: Option<u64>,
    buffer: u64,
    limit: usize,
    rules: DYNAMIC_TIME_ZONE_INFORMATION,
}

impl Slots {
    pub(in crate::google::workspace) fn new(args: Value, configured: Option<&str>) -> Result<Self> {
        let args: Args = parse(args)?;
        let buffer = args.buffer_minutes.unwrap_or(0);
        if !(1..=14).contains(&args.windows.len())
            || args
                .duration_minutes
                .is_some_and(|d| !(1..=1440).contains(&d))
            || buffer > 180
        {
            return Err(INVALID);
        }
        let buffer = buffer * 60;
        let name = args.time_zone.as_deref().or(configured).ok_or(zone::ZONE)?;
        let rules = zone::rules(name)?;
        let mut windows = Vec::new();
        for proposal in args.windows {
            let resolve = |text: &str| {
                let value = Instant::parse(&zone::resolve(text, &rules)?).ok_or(INVALID)?;
                if value.nanos != 0 {
                    return Err(INVALID);
                }
                Ok(value.seconds)
            };
            let start = resolve(&proposal.start_time)?;
            let end = resolve(&proposal.end_time)?;
            if start >= end || end - start > 25 * 3600 {
                return Err(INVALID);
            }
            windows.push((start, end));
        }
        let start = windows
            .iter()
            .map(|w| w.0)
            .min()
            .ok_or(INVALID)?
            .checked_sub(buffer)
            .ok_or(INVALID)?;
        let end = windows.iter().map(|w| w.1).max().ok_or(INVALID)? + buffer;
        let coverage = Window::bounds(
            Bounds {
                start_time: schedule::utc(start),
                end_time: schedule::utc(end),
                calendar_id: args.calendar_id,
            },
            Some(name),
        )?;
        Ok(Self {
            coverage,
            windows,
            duration: args.duration_minutes.map(|d| d * 60),
            buffer,
            limit: page_size(args.max_results)?,
            rules,
        })
    }

    pub(in crate::google::workspace) fn label(&self) -> String {
        format!(
            "Compare {} proposed windows, {} with {} min buffers. One FreeBusy read covering {}",
            self.windows.len(),
            self.duration.map_or_else(
                || "whole windows".to_owned(),
                |d| format!("{} min meetings", d / 60)
            ),
            self.buffer / 60,
            self.coverage.label()
        )
    }

    pub(in crate::google::workspace) fn scope(&self) -> String {
        format!(
            "slots:{}:{:?}:{:?}:{}:{}",
            self.coverage.busy_scope(),
            self.windows,
            self.duration,
            self.buffer,
            self.limit
        )
    }

    pub(in crate::google::workspace) async fn run(&self, reader: &Reader<'_, '_>) -> Result<Batch> {
        let busy = self.coverage.checked_busy(reader).await?;
        self.select(&busy, crate::chatgpt::auth::now())
    }

    // Windows can overlap or arrive out of order. Preserve original one-based indices.
    fn select(&self, busy: &[(Instant, Instant)], now: u64) -> Result<Batch> {
        let mut candidates = Vec::new();
        let mut fits = Vec::new();
        for (i, &(start, end)) in self.windows.iter().enumerate() {
            let length = self.duration.unwrap_or(end - start);
            let mut next = start.max(now);
            let mut found = false;
            for (from, to) in busy
                .iter()
                .map(|(from, to)| {
                    (
                        from.seconds.saturating_sub(self.buffer),
                        to.seconds + u64::from(to.nanos != 0) + self.buffer,
                    )
                })
                .chain(std::iter::once((end, end)))
            {
                if to <= next {
                    continue;
                }
                // Round fractional busy bounds outwards. A buffer may cross either window edge.
                let stop = from.min(end);
                let mut count = 0;
                while next + length <= stop && count <= self.limit {
                    candidates.push((next, next + length, i + 1));
                    found = true;
                    next += length;
                    count += 1;
                }
                next = next.max(to);
                if next >= end {
                    break;
                }
            }
            fits.push(found);
        }
        candidates.sort_unstable();
        candidates.dedup_by_key(|v| (v.0, v.1));
        let more = candidates.len() > self.limit;
        let mut slots = Vec::new();
        for (start, end, index) in candidates.into_iter().take(self.limit) {
            slots.push(json!({"window":index,"start_time":display(&self.rules,start)?,
                "end_time":display(&self.rules,end)?,"start_utc":schedule::utc(start),"end_utc":schedule::utc(end)}));
        }
        Ok(Batch::new(
            json!({"calendar_id":self.coverage.calendar,"time_zone":self.coverage.zone,
            "checked_at":schedule::utc(now),"buffer_minutes":self.buffer/60,
            "window_has_future_fit":fits,"slots":slots,"more_options":more}),
        ))
    }
}

pub(in crate::google::workspace) fn display(
    rules: &DYNAMIC_TIME_ZONE_INFORMATION,
    seconds: u64,
) -> Result<String> {
    const EPOCH: u64 = 11_644_473_600;
    let utc = calendar((seconds + EPOCH) * 10_000_000).ok_or(zone::ZONE)?;
    let wall = local(rules, utc).ok_or(zone::ZONE)?;
    let value = (ticks(wall).ok_or(zone::ZONE)? / 10_000_000)
        .checked_sub(EPOCH)
        .ok_or(zone::ZONE)?;
    let offset = value.abs_diff(seconds) / 60;
    Ok(format!(
        "{}{}{:02}:{:02}",
        schedule::utc(value).trim_end_matches('Z'),
        if value < seconds { "-" } else { "+" },
        offset / 60,
        offset % 60
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_slots_include_boundary_buffers_and_check_each_proposal() {
        let args = json!({"time_zone":"UTC","duration_minutes":60,"buffer_minutes":15,"windows":[
            {"start_time":"2026-12-15T09:00:00","end_time":"2026-12-15T12:00:00"},
            {"start_time":"2026-12-15T10:00:00","end_time":"2026-12-15T11:00:00"}]});
        let plan = Slots::new(args, None).unwrap();
        assert_eq!(plan.coverage.start_arg, "2026-12-15T08:45:00Z");
        assert_eq!(plan.coverage.end_arg, "2026-12-15T12:15:00Z");
        let at = |s: &str| Instant::parse(&format!("2026-12-15T{s}Z")).unwrap();
        let busy = [
            (at("08:45:00"), at("08:57:00")),
            (at("10:30:00"), at("10:45:00")),
        ];
        let out = plan.select(&busy, 0).unwrap().output;
        assert_eq!(out["window_has_future_fit"], json!([true, false]));
        assert_eq!(out["slots"][0]["start_utc"], "2026-12-15T09:12:00Z");
        assert_eq!(out["slots"][1]["start_utc"], "2026-12-15T11:00:00Z");
        assert_eq!(
            plan.select(&busy, at("11:00:01").seconds).unwrap().output["slots"],
            json!([])
        );
    }

    #[test]
    fn google_slots_check_entire_offers_and_handle_dst_in_elapsed_time() {
        let mut args = json!({"time_zone":"America/Toronto","windows":[
            {"start_time":"2026-03-08T01:30:00","end_time":"2026-03-08T03:30:00"}]});
        let plan = Slots::new(args.clone(), None).unwrap();
        let out = plan.select(&[], 0).unwrap().output;
        assert_eq!(out["slots"][0]["start_time"], "2026-03-08T01:30:00-05:00");
        assert_eq!(out["slots"][0]["end_time"], "2026-03-08T03:30:00-04:00");
        let busy = [(plan.coverage.start, plan.coverage.end)];
        assert_eq!(
            plan.select(&busy, 0).unwrap().output["window_has_future_fit"],
            json!([false])
        );
        args["duration_minutes"] = json!(61);
        assert_eq!(
            Slots::new(args.clone(), None)
                .unwrap()
                .select(&[], 0)
                .unwrap()
                .output["slots"],
            json!([])
        );
        args["windows"][0]["start_time"] = json!("2026-03-08T02:30:00");
        assert!(Slots::new(args, None).is_err());
    }
}
