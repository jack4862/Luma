//! PolicyGate：AI 调度的策略闸门。默认在播放期间暂停 AI。

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PolicyDecision {
    Run,
    Pause,
    Defer,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyInput {
    pub ai_enabled: bool,
    pub playing: bool,
    pub fullscreen: bool,
    pub on_battery: bool,
    pub charging: bool,
    /// 0..1，可用内存比例。
    pub free_memory_ratio: f64,
    /// 0..1，可用磁盘比例。
    pub free_disk_ratio: f64,
    pub circuit_open: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PolicyOutcome {
    pub decision: PolicyDecision,
    pub reason: String,
}

pub const MIN_FREE_MEMORY_RATIO: f64 = 0.30;
pub const MIN_FREE_DISK_RATIO: f64 = 0.02;

pub fn evaluate(input: &PolicyInput) -> PolicyOutcome {
    if !input.ai_enabled {
        return PolicyOutcome {
            decision: PolicyDecision::Pause,
            reason: "user_disabled".into(),
        };
    }
    if input.fullscreen {
        return PolicyOutcome {
            decision: PolicyDecision::Pause,
            reason: "fullscreen".into(),
        };
    }
    if input.playing {
        return PolicyOutcome {
            decision: PolicyDecision::Pause,
            reason: "playing".into(),
        };
    }
    if input.on_battery && !input.charging {
        return PolicyOutcome {
            decision: PolicyDecision::Pause,
            reason: "on_battery".into(),
        };
    }
    if input.circuit_open {
        return PolicyOutcome {
            decision: PolicyDecision::Defer,
            reason: "circuit_open".into(),
        };
    }
    if input.free_memory_ratio < MIN_FREE_MEMORY_RATIO {
        return PolicyOutcome {
            decision: PolicyDecision::Defer,
            reason: "low_memory".into(),
        };
    }
    if input.free_disk_ratio < MIN_FREE_DISK_RATIO {
        return PolicyOutcome {
            decision: PolicyDecision::Defer,
            reason: "low_disk".into(),
        };
    }
    PolicyOutcome {
        decision: PolicyDecision::Run,
        reason: "ok".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> PolicyInput {
        PolicyInput {
            ai_enabled: true,
            playing: false,
            fullscreen: false,
            on_battery: false,
            charging: false,
            free_memory_ratio: 0.6,
            free_disk_ratio: 0.5,
            circuit_open: false,
        }
    }

    #[test]
    fn runs_when_idle() {
        assert_eq!(evaluate(&base()).decision, PolicyDecision::Run);
    }

    #[test]
    fn pauses_when_playing_or_fullscreen() {
        let mut i = base();
        i.playing = true;
        assert_eq!(evaluate(&i).decision, PolicyDecision::Pause);
        let mut i2 = base();
        i2.fullscreen = true;
        assert_eq!(evaluate(&i2).decision, PolicyDecision::Pause);
    }

    #[test]
    fn pauses_on_battery_unless_charging() {
        let mut i = base();
        i.on_battery = true;
        assert_eq!(evaluate(&i).decision, PolicyDecision::Pause);
        i.charging = true;
        assert_eq!(evaluate(&i).decision, PolicyDecision::Run);
    }

    #[test]
    fn defers_on_low_memory_or_circuit() {
        let mut i = base();
        i.free_memory_ratio = 0.1;
        assert_eq!(evaluate(&i).decision, PolicyDecision::Defer);
        let mut i2 = base();
        i2.circuit_open = true;
        assert_eq!(evaluate(&i2).decision, PolicyDecision::Defer);
    }

    #[test]
    fn disabled_ai_never_runs() {
        let mut i = base();
        i.ai_enabled = false;
        assert_eq!(evaluate(&i).decision, PolicyDecision::Pause);
    }
}
