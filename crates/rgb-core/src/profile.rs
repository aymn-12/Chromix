use serde::{Deserialize, Serialize};

use crate::effect::EffectSpec;

/// A saved lighting configuration that can be restored later.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub effect: EffectSpec,
}

impl Profile {
    pub fn new(name: impl Into<String>, effect: EffectSpec) -> Self {
        Self {
            name: name.into(),
            effect: effect.normalized(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_round_trips_through_json() {
        let profile = Profile::new("Gaming", EffectSpec::default());
        let json = serde_json::to_string(&profile).expect("serialize");
        let decoded: Profile = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(profile, decoded);
    }
}