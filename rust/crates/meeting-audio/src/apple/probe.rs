use objc2::rc::autoreleasepool;
use objc2_foundation::NSURL;

use super::loading::{asset, loaded};
use super::paths::file_url;
use super::samples::Samples;
use crate::speech::{self, WindowLevels};

pub struct Probe {
    pub has_speech: bool,
    pub duration: Option<f64>,
}

pub fn probe(path: &str) -> Probe {
    autoreleasepool(|_| {
        let url = file_url(path);
        Probe { has_speech: speech::has_speech(&window_levels(&url).unwrap_or_default()), duration: duration(&url) }
    })
}

fn duration(url: &NSURL) -> Option<f64> {
    let asset = asset(url);
    if !loaded(&*asset, "duration") {
        return None;
    }
    let seconds = unsafe { asset.duration().seconds() };
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

fn window_levels(url: &NSURL) -> Option<Vec<f32>> {
    let samples = Samples::open(url)?;
    let mut windows = WindowLevels::default();
    while let Some(heard) = autoreleasepool(|_| samples.next()) {
        for sample in heard {
            windows.push(sample);
        }
    }
    Some(windows.finish())
}
