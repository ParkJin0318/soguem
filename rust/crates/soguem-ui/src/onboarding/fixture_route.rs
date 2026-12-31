use crate::initial_hash::initial_hash;

jskit::string_enum! {
    pub enum OnboardingStage { Welcome = "welcome", Style = "style", Setup = "setup" }
}

const ROUTE: &str = "#/onboarding/fixture";

#[derive(Clone, Debug, PartialEq)]
pub struct FixtureScene {
    pub scene: String,
    pub scheme: Option<String>,
}

pub fn scene_of(hash: &str) -> FixtureScene {
    let mut parts = hash.split('/').skip(3);
    FixtureScene { scene: parts.next().unwrap_or("fresh").to_owned(), scheme: parts.next().map(str::to_owned) }
}

pub fn stage_of(hash: &str) -> Option<OnboardingStage> {
    if !hash.starts_with(ROUTE) {
        return None;
    }
    Some(match scene_of(hash).scene.as_str() {
        "welcome" => OnboardingStage::Welcome,
        "style" => OnboardingStage::Style,
        _ => OnboardingStage::Setup,
    })
}

pub fn onboarding_fixture_requested() -> bool {
    initial_hash().starts_with(ROUTE)
}

pub fn onboarding_fixture_scene() -> FixtureScene {
    scene_of(&initial_hash())
}

pub fn onboarding_fixture_stage() -> Option<OnboardingStage> {
    stage_of(&initial_hash())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 장면은_해시의_넷째_조각이고_없으면_fresh_다() {
        assert_eq!(scene_of("#/onboarding/fixture"), FixtureScene { scene: "fresh".to_owned(), scheme: None });
        assert_eq!(scene_of("#/onboarding/fixture/chat/dark"), FixtureScene { scene: "chat".to_owned(), scheme: Some("dark".to_owned()) });
        assert_eq!(scene_of("#/onboarding/fixture/").scene, "");
    }

    #[test]
    fn 단계는_welcome_과_style_만_따로_열고_나머지는_setup_이다() {
        assert_eq!(stage_of("#/kit/fixture"), None);
        assert_eq!(stage_of("#/onboarding/fixture/welcome"), Some(OnboardingStage::Welcome));
        assert_eq!(stage_of("#/onboarding/fixture/style/light"), Some(OnboardingStage::Style));
        assert_eq!(stage_of("#/onboarding/fixture/ready"), Some(OnboardingStage::Setup));
        assert_eq!(stage_of("#/onboarding/fixture"), Some(OnboardingStage::Setup));
    }
}
