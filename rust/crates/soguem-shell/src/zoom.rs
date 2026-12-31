use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const ZOOM_FILE: &str = "zoom";
const ZOOM_BASE: f64 = 1.2;
const ZOOM_STEP: f64 = 0.5;
const ZOOM_LIMIT: f64 = 9.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoomChange {
    In,
    Out,
    Reset,
}

pub struct Zoom {
    file: PathBuf,
    level: Mutex<f64>,
}

impl Zoom {
    pub fn load(data_folder: &Path) -> Self {
        let file = data_folder.join(ZOOM_FILE);
        let stored = fs::read_to_string(&file).ok().and_then(|text| text.trim().parse::<f64>().ok());
        let level = stored.filter(|level| level.is_finite()).unwrap_or(0.0).clamp(-ZOOM_LIMIT, ZOOM_LIMIT);
        Zoom { file, level: Mutex::new(level) }
    }

    pub fn factor(&self) -> f64 {
        ZOOM_BASE.powf(self.level())
    }

    pub fn change(&self, change: ZoomChange) -> std::io::Result<f64> {
        let level = match change {
            ZoomChange::In => self.level() + ZOOM_STEP,
            ZoomChange::Out => self.level() - ZOOM_STEP,
            ZoomChange::Reset => 0.0,
        }
        .clamp(-ZOOM_LIMIT, ZOOM_LIMIT);
        *self.level.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = level;
        fs::write(&self.file, level.to_string())?;
        Ok(self.factor())
    }

    fn level(&self) -> f64 {
        *self.level.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
