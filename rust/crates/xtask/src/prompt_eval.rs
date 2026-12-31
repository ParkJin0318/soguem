#[cfg(feature = "agents")]
pub mod onboarding;
pub mod report;
#[cfg(feature = "agents")]
pub mod run;
#[cfg(feature = "agents")]
pub mod summary;

pub const USAGE: &str = "[--label 이름] [--runs N] [--concurrency N] [--scenarios 이름,…] [--onboarding-model 모델] [--onboarding-agent 에이전트] [--summary-agent 에이전트] [--summary-model 모델]";
