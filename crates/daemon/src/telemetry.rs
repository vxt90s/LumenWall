use std::{
    mem::size_of,
    time::{Duration, Instant},
};

use lumenwall_shared::Telemetry;
use windows::{
    Win32::{
        Foundation::FILETIME,
        System::{
            Performance::*,
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    },
    core::{PCWSTR, w},
};

pub struct Sampler {
    last: Option<(Instant, u64)>,
    last_sample: Option<Instant>,
    counters: Option<Counters>,
    values: Telemetry,
}

impl Sampler {
    pub fn new() -> Self {
        Self {
            last: None,
            last_sample: None,
            counters: None,
            values: Telemetry::default(),
        }
    }

    pub fn update(&mut self) -> &Telemetry {
        let now = Instant::now();
        if self
            .last_sample
            .is_some_and(|sample| now.duration_since(sample) < Duration::from_millis(2000))
        {
            return &self.values;
        }
        self.last_sample = Some(now);
        let mut memory = PROCESS_MEMORY_COUNTERS::default();
        let (mut started, mut exited, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: Buffers are caller-owned; the pseudo-handle is this process.
        unsafe {
            let process = GetCurrentProcess();
            if GetProcessMemoryInfo(
                process,
                &mut memory,
                size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            )
            .is_ok()
            {
                self.values.ram_mb = Some(memory.WorkingSetSize as f64 / 1048576.0);
            }
            if GetProcessTimes(process, &mut started, &mut exited, &mut kernel, &mut user).is_ok() {
                let ticks = |time: FILETIME| {
                    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
                };
                let total = ticks(kernel) + ticks(user);
                let cpus = std::thread::available_parallelism().map_or(1, |v| v.get()) as f64;
                self.values.cpu = self.last.map(|(then, previous)| {
                    total.saturating_sub(previous) as f64
                        / 100000.0
                        / now.duration_since(then).as_secs_f64()
                        / cpus
                });
                self.last = Some((now, total));
            }
        }
        if self.counters.is_none() {
            self.counters = Counters::new();
        }
        if let Some(counters) = &self.counters {
            let (gpu, vram) = counters.sample();
            self.values.gpu = gpu;
            self.values.vram_mb = vram;
        }
        &self.values
    }
}

struct Counters {
    query: PDH_HQUERY,
    gpu: PDH_HCOUNTER,
    vram: PDH_HCOUNTER,
    prefix: String,
}

impl Counters {
    fn new() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: The query and counters stay live until this structure drops.
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut counters = Self {
                query,
                gpu: Default::default(),
                vram: Default::default(),
                prefix: format!("pid_{}_", std::process::id()),
            };
            let _ = PdhAddEnglishCounterW(
                query,
                w!("\\GPU Engine(*)\\Utilization Percentage"),
                0,
                &mut counters.gpu,
            );
            let _ = PdhAddEnglishCounterW(
                query,
                w!("\\GPU Process Memory(*)\\Dedicated Usage"),
                0,
                &mut counters.vram,
            );
            Some(counters)
        }
    }

    fn sample(&self) -> (Option<f64>, Option<f64>) {
        // SAFETY: self owns both PDH handles.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return (None, None);
        }
        let gpu = self
            .values(self.gpu)
            .map(|v| v.into_iter().fold(0.0, f64::max));
        let memory = self
            .values(self.vram)
            .map(|v| v.iter().sum::<f64>() / 1048576.0);
        (gpu, memory)
    }

    fn values(&self, counter: PDH_HCOUNTER) -> Option<Vec<f64>> {
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: The aligned buffer holds PDH's strings until they are copied.
        unsafe {
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None)
                != PDH_MORE_DATA
            {
                return None;
            }
            let mut storage = vec![0u64; (bytes as usize).div_ceil(size_of::<u64>())];
            let array = storage.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                Some(array),
            ) != 0
            {
                return None;
            }
            let items = std::slice::from_raw_parts(array, count as usize);
            Some(
                items
                    .iter()
                    .filter(|item| {
                        item.FmtValue.CStatus <= 1
                            && item
                                .szName
                                .to_string()
                                .is_ok_and(|name| name.starts_with(&self.prefix))
                    })
                    .map(|item| item.FmtValue.Anonymous.doubleValue.max(0.0))
                    .collect(),
            )
        }
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        // SAFETY: Closing the query closes its counters.
        let _ = unsafe { PdhCloseQuery(self.query) };
    }
}
