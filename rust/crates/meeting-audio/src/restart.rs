use std::time::Duration;

pub const ATTEMPTS: u32 = 5;
pub const INTERVAL: Duration = Duration::from_secs(3);
pub const NO_INPUT_FORMAT: &str = "입력 형식을 얻지 못했습니다";

#[derive(Default)]
pub struct Restarts {
    stopped: bool,
    generation: u64,
}

impl Restarts {
    pub fn resume(&mut self) {
        self.stopped = false;
    }

    pub fn stop(&mut self) {
        self.stopped = true;
        self.generation += 1;
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    pub fn begin(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    pub fn is_current(&self, generation: u64) -> bool {
        !self.stopped && generation == self.generation
    }
}

pub fn next_attempt(attempt: u32) -> Option<u32> {
    Some(attempt + 1).filter(|next| *next < ATTEMPTS)
}

pub fn gave_up_message(reason: Option<&str>) -> String {
    format!("마이크 엔진을 다시 켜지 못해 마이크 녹음을 포기합니다: {}", reason.unwrap_or(NO_INPUT_FORMAT))
}
