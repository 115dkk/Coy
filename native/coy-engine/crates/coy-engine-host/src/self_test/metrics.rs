use serde_json::{Value, json};
use std::time::{Duration, Instant};

// Reserved Ping values for this binary only. The frame channel has no close message.
pub const CLOSE: u64 = u64::MAX;
pub const PREFIX: &str = "coy-probe:";

/// What a desktop would say over its link, which a guest does not have. Each is a Ping too, far above the numbers of the samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    ScrollTo { x: u16, y: u16 },
    Zoom { percent: u16 },
}

const SCROLL_TO: u64 = 1 << 40;
const ZOOM: u64 = 1 << 41;

impl Order {
    pub fn ping(self) -> u64 {
        match self {
            Order::ScrollTo { x, y } => SCROLL_TO | u64::from(x) << 16 | u64::from(y),
            Order::Zoom { percent } => ZOOM | u64::from(percent),
        }
    }

    pub fn of(ping: u64) -> Option<Self> {
        match ping & !0xffff_ffff {
            SCROLL_TO => Some(Order::ScrollTo { x: (ping >> 16) as u16, y: ping as u16 }),
            ZOOM => Some(Order::Zoom { percent: ping as u16 }),
            _ => None,
        }
    }
}

pub fn emit(data: Value) {
    println!("{PREFIX}{data}");
}

pub fn read_message(line: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(line.strip_prefix(PREFIX)?).ok()?;
    value.is_object().then_some(value)
}

#[derive(Default)]
pub struct Mean {
    count: u64,
    total: Duration,
}

impl Mean {
    pub fn add(&mut self, d: Duration) {
        self.count += 1;
        self.total += d;
    }
    pub fn ms(&self) -> Option<f64> {
        (self.count > 0).then(|| self.total.as_secs_f64() * 1000.0 / self.count as f64)
    }
}

#[derive(Default)]
pub struct Timings {
    pub spin: Mean,
    pub paint: Mean,
    pub read: Mean,
    pub swizzle: Mean,
}

impl Timings {
    pub fn sample(&mut self, id: u64) {
        emit(json!({"id":id, "cpu_ms":cpu_ms(), "peak_bytes":peak_bytes(), "spins":self.spin.count,
            "painted":self.paint.count, "spin_ms":self.spin.ms(),"paint_ms":self.paint.ms(),
            "read_back_ms":self.read.ms(), "swizzle_ms":self.swizzle.ms()}));
        *self = Self::default();
    }
}

#[derive(Default)]
pub struct Arrivals {
    last: Option<Instant>,
    rates: Vec<f64>,
    copy: Mean,
}

impl Arrivals {
    pub fn add(&mut self, at: Instant, copy: Duration) {
        if let Some(last) = self.last.replace(at)
            && at > last
        {
            self.rates.push(1.0 / (at - last).as_secs_f64());
        }
        self.copy.add(copy);
    }
    pub fn result(mut self, elapsed: Duration, before: &Value, mut after: Value) -> Value {
        self.rates.sort_by(f64::total_cmp);
        let p5 = self.rates.get(self.rates.len().div_ceil(20).saturating_sub(1));
        let cpu = before["cpu_ms"].as_f64().zip(after["cpu_ms"].as_f64()).map(|(a, b)| b - a);
        after["cpu_ms"] = json!(cpu);
        after.as_object_mut().and_then(|sample| sample.remove("id"));
        json!({"frames":self.copy.count,"seconds":elapsed.as_secs_f64(),"fps":self.copy.count as f64 / elapsed.as_secs_f64(),
            "p5_fps":p5, "copy_ms":self.copy.ms(), "guest":after})
    }
}

#[cfg(target_os = "linux")]
fn cpu_ms() -> Option<f64> {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: ts is writable for the duration of the call.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    (rc == 0).then(|| ts.tv_sec as f64 * 1000.0 + ts.tv_nsec as f64 / 1e6)
}

#[cfg(target_os = "linux")]
pub fn peak_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|s| s.strip_prefix("VmHWM:"))?;
    line.split_whitespace().next()?.parse::<u64>().ok()?.checked_mul(1024)
}

#[cfg(windows)]
fn cpu_ms() -> Option<f64> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the process handle is borrowed and the four outputs are distinct.
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut start, &mut end, &mut kernel, &mut user) };
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    (ok != 0).then(|| (ticks(kernel) + ticks(user)) as f64 / 10_000.0)
}

#[cfg(windows)]
pub fn peak_bytes() -> Option<u64> {
    use windows_sys::Win32::System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS { cb: size, ..Default::default() };
    // SAFETY: the buffer has the size passed to GetProcessMemoryInfo.
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    (ok != 0).then_some(counters.PeakWorkingSetSize as u64)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn cpu_ms() -> Option<f64> {
    None
}
#[cfg(not(any(windows, target_os = "linux")))]
pub fn peak_bytes() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearest_rank_and_process_time_delta() {
        let mut samples = Arrivals::default();
        let mut now = Instant::now();
        for ms in [0, 10, 20, 50] {
            now += Duration::from_millis(ms);
            samples.add(now, Duration::from_micros(125));
        }
        let result = samples.result(Duration::from_secs(2), &json!({"cpu_ms":9}), json!({"cpu_ms":12}));
        assert_eq!(result["fps"], 2.0);
        assert_eq!(result["p5_fps"], 20.0);
        assert_eq!(result["copy_ms"], 0.125);
        assert_eq!(result["guest"]["cpu_ms"], 3.0);
    }
    #[test]
    fn idle_has_no_estimate_for_missing_samples() {
        let result = Arrivals::default().result(Duration::from_secs(5), &json!({}), json!({}));
        assert_eq!(result["frames"], 0);
        for key in ["copy_ms", "p5_fps"] {
            assert!(result[key].is_null());
        }
    }
    #[test]
    fn an_order_is_no_sample_and_no_farewell() {
        for order in [Order::ScrollTo { x: 0, y: 0 }, Order::ScrollTo { x: 1000, y: u16::MAX }, Order::Zoom { percent: 200 }] {
            assert_eq!(Order::of(order.ping()), Some(order));
        }
        assert_eq!([0, 7, u64::from(u32::MAX), CLOSE].map(Order::of), [None; 4]);
    }
    #[test]
    fn ignores_diagnostics_and_malformed_messages() {
        for line in ["unrelated", "coy-probe:[]", "coy-probe:{"] {
            assert!(read_message(line).is_none());
        }
        assert_eq!(read_message("coy-probe:{\"id\":7}").unwrap()["id"], 7);
    }
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn process_counters_are_available() {
        assert!(peak_bytes().unwrap() > 0);
        assert!(cpu_ms().unwrap() >= 0.0);
    }
}
