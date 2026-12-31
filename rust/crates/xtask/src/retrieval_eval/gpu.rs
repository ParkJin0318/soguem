use std::cell::RefCell;
use std::process::{Command, Stdio};
use std::rc::Rc;

use jskit::num::round;
use jskit::regex::RegexExt;
use jskit::rt::{Timer, set_interval};
use jskit::{Num, re};
use serde::Serialize;

pub const SAMPLE_MS: u64 = 250;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Usage {
    pub mean: Num,
    pub p90: Num,
    pub samples: usize,
}

fn ioreg(class: &str) -> String {
    let out = Command::new("ioreg").args(["-r", "-d", "1", "-w", "0", "-c", class]).stdin(Stdio::null()).stderr(Stdio::inherit()).output();
    out.map(|out| String::from_utf8_lossy(&out.stdout).into_owned()).unwrap_or_default()
}

fn count(text: &str) -> f64 {
    text.parse().unwrap_or(0.0)
}

pub fn client_nanoseconds(listing: &str, pids: &[i64]) -> f64 {
    let creator = re!(r#""IOUserClientCreator" = "pid ([0-9]+),"#);
    let time = re!(r#""accumulatedGPUTime"=([0-9]+)"#);
    let wanted = |entry: &&str| creator.group(entry, 1).and_then(|pid| pid.parse().ok()).is_some_and(|pid: i64| pids.contains(&pid));
    let entries = listing.split("\n+-o ").filter(wanted);
    entries
        .flat_map(|entry| time.captures_iter(entry))
        .flatten()
        .filter_map(|found| Some(count(found.get(1)?.as_str())))
        .fold(0.0, |total, spent| total + spent)
}

pub fn listed_utilization(listing: &str) -> Option<f64> {
    re!(r#""Device Utilization %"=([0-9]+)"#).group(listing, 1).map(|share| count(&share))
}

pub fn gpu_nanoseconds(pids: &[i64]) -> f64 {
    client_nanoseconds(&ioreg("AGXDeviceUserClient"), pids)
}

pub fn device_utilization() -> Option<f64> {
    listed_utilization(&ioreg("IOAccelerator"))
}

pub fn usage_of(samples: &[f64]) -> Usage {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mean = if samples.is_empty() { 0.0 } else { samples.iter().sum::<f64>() / samples.len() as f64 };
    let p90 = sorted.get((sorted.len() as f64 * 0.9) as usize).copied().unwrap_or(0.0);
    Usage { mean: Num(round(mean * 10.0) / 10.0), p90: Num(p90), samples: samples.len() }
}

pub struct Sampling {
    timer: Timer,
    samples: Rc<RefCell<Vec<f64>>>,
}

pub fn sample_utilization(interval_ms: u64) -> Sampling {
    let samples: Rc<RefCell<Vec<f64>>> = Rc::default();
    let taken = samples.clone();
    let timer = set_interval(interval_ms, move || taken.borrow_mut().extend(device_utilization()));
    Sampling { timer, samples }
}

impl Sampling {
    pub fn stop(self) -> Usage {
        self.timer.clear();
        usage_of(&self.samples.borrow())
    }
}
