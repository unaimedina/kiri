//! Processor and GPU use from Windows' performance counters, as Task Manager shows them.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use windows::core::{w, PCWSTR};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA,
    PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};

/// Percents; `None` when Windows doesn't count it.
#[derive(Default)]
pub(super) struct Sample {
    pub cpu: Option<u32>,
    pub gpu: Option<u32>,
}

/// The counters measure between two collections, so the query stays open.
struct Query {
    query: PDH_HQUERY,
    cpu: Option<PDH_HCOUNTER>,
    gpu: Option<PDH_HCOUNTER>,
}

// SAFETY: the handles can be used from any thread, one at a time, which the mutex ensures.
unsafe impl Send for Query {}

fn number(value: &PDH_FMT_COUNTERVALUE) -> Option<f64> {
    if ![PDH_CSTATUS_VALID_DATA, PDH_CSTATUS_NEW_DATA].contains(&value.CStatus) {
        return None;
    }
    // SAFETY: every value here is asked for as a double.
    let number = unsafe { value.Anonymous.doubleValue };
    number.is_finite().then_some(number)
}

fn percent(value: f64) -> u32 {
    value.round().clamp(0.0, 100.0) as u32
}

/// The busiest engine. Each instance is what one process uses of an engine, named
/// `pid_<pid>_<engine>`.
fn busiest_engine(instances: impl IntoIterator<Item = (String, f64)>) -> u32 {
    let mut engines: HashMap<String, f64> = HashMap::new();
    for (name, value) in instances {
        if name.ends_with("_Total") {
            continue;
        }
        let engine = name
            .strip_prefix("pid_")
            .and_then(|rest| rest.split_once('_'))
            .map_or(name.as_str(), |(_, engine)| engine);
        *engines.entry(engine.to_owned()).or_default() += value.max(0.0);
    }
    percent(engines.into_values().fold(0.0, f64::max))
}

impl Query {
    fn open() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: a plain out parameter; the query lives as long as the process.
        if unsafe { PdhOpenQueryW(None, 0, &mut query) } != 0 {
            return None;
        }
        // English paths: the normal ones are translated by Windows.
        let add = |path: PCWSTR| {
            let mut counter = PDH_HCOUNTER::default();
            // SAFETY: the query is open and the path NUL-terminated.
            (unsafe { PdhAddEnglishCounterW(query, path, 0, &mut counter) } == 0).then_some(counter)
        };
        Some(Self {
            query,
            cpu: add(w!("\\Processor Information(_Total)\\% Processor Utility"))
                .or_else(|| add(w!("\\Processor(_Total)\\% Processor Time"))),
            gpu: add(w!("\\GPU Engine(*)\\Utilization Percentage")),
        })
    }

    fn sample(&self) -> Sample {
        // SAFETY: the query is open.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return Sample::default();
        }
        Sample {
            cpu: self
                .cpu
                .map(|counter| percent(single(counter).unwrap_or(0.0))),
            gpu: self.gpu.map(|counter| busiest_engine(instances(counter))),
        }
    }
}

fn single(counter: PDH_HCOUNTER) -> Option<f64> {
    let mut value = PDH_FMT_COUNTERVALUE::default();
    // SAFETY: the counter belongs to an open query.
    let status = unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value) };
    (status == 0).then(|| number(&value)).flatten()
}

/// The value of each instance. They come and go with the processes.
fn instances(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    let (mut bytes, mut count) = (0, 0);
    // SAFETY: the buffer has at least `bytes` bytes, aligned for the items; the names that
    // follow the items are read while it lives.
    unsafe {
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None);
        let room = (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
        let mut items = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); room];
        let status = PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut bytes,
            &mut count,
            Some(items.as_mut_ptr()),
        );
        if room == 0 || status != 0 {
            return Vec::new();
        }
        items[..(count as usize).min(room)]
            .iter()
            .filter_map(|item| Some((item.szName.to_string().ok()?, number(&item.FmtValue)?)))
            .collect()
    }
}

pub(super) fn sample() -> Sample {
    static QUERY: LazyLock<Option<Mutex<Query>>> = LazyLock::new(|| Query::open().map(Mutex::new));
    QUERY
        .as_ref()
        .map(|query| {
            query
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sample()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percents_are_rounded_and_limited() {
        assert_eq!([104.7, 12.5, -1.0].map(percent), [100, 13, 0]);
    }

    #[test]
    fn processes_add_up_per_engine() {
        let instances = [
            ("pid_4_luid_0_eng_0_engtype_3D", 30.0),
            ("pid_812_luid_0_eng_0_engtype_3D", 15.0),
            ("pid_812_luid_0_eng_1_engtype_Copy", 40.0),
            ("_Total", 90.0),
        ];
        let owned = instances.map(|(name, value)| (name.to_owned(), value));
        assert_eq!(busiest_engine(owned), 45);
        assert_eq!(busiest_engine([]), 0);
    }
}
