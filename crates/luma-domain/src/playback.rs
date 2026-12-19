//! 播放状态机与幂等 Reducer。
//!
//! 规则：
//! - 任何事件都带 `sessionId` 与 `generation`，旧代次直接丢弃；
//! - `property-change` 的初始值与后续增量可能重复，Reducer 必须幂等；
//! - 离散事件立即发出，位置类信号由上层合并后再送入。

use crate::error::ErrorCode;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackState {
    Idle,
    Launching,
    Loading,
    Playing,
    Paused,
    Ended,
    Crashed,
    Recovering,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EndReason {
    Eof,
    Stopped,
    Error,
    Crashed,
    Replaced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfo {
    pub id: i64,
    pub kind: TrackKind,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub selected: bool,
    pub default_track: bool,
    pub external: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChapterInfo {
    pub title: Option<String>,
    pub start_ms: i64,
}

/// 对外快照：不包含绝对路径、mpv 原始 JSON、token 或未映射错误。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PlayerSnapshot {
    pub state: PlaybackState,
    pub position_ms: i64,
    pub duration_ms: Option<i64>,
    pub paused: bool,
    pub volume: f32,
    pub muted: bool,
    pub speed: f32,
    pub vo_configured: bool,
    pub file_loaded: bool,
    pub eof_reached: bool,
    pub fullscreen: bool,
    pub tracks: Vec<TrackInfo>,
    pub chapters: Vec<ChapterInfo>,
}

impl Default for PlayerSnapshot {
    fn default() -> Self {
        Self {
            state: PlaybackState::Launching,
            position_ms: 0,
            duration_ms: None,
            paused: false,
            volume: 100.0,
            muted: false,
            speed: 1.0,
            vo_configured: false,
            file_loaded: false,
            eof_reached: false,
            fullscreen: false,
            tracks: Vec::new(),
            chapters: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlaybackSignal {
    Position { position_ms: i64 },
    Duration { duration_ms: Option<i64> },
    Pause { paused: bool },
    EofReached { reached: bool },
    VoConfigured { configured: bool },
    Volume { volume: f32 },
    Mute { muted: bool },
    Speed { speed: f32 },
    Fullscreen { fullscreen: bool },
    Tracks { tracks: Vec<TrackInfo> },
    Chapters { chapters: Vec<ChapterInfo> },
    FileLoaded,
    EndFile { reason: EndReason },
    Crash,
    RecoveryStarted,
    RecoveryFailed { code: ErrorCode, message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PlaybackEvent {
    #[serde(rename_all = "camelCase")]
    Snapshot {
        session_id: String,
        generation: i64,
        state: PlayerSnapshot,
    },
    #[serde(rename_all = "camelCase")]
    Position {
        session_id: String,
        generation: i64,
        position_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    Tracks {
        session_id: String,
        generation: i64,
        tracks: Vec<TrackInfo>,
    },
    #[serde(rename_all = "camelCase")]
    Ended {
        session_id: String,
        generation: i64,
        reason: EndReason,
    },
    #[serde(rename_all = "camelCase")]
    Error {
        session_id: String,
        generation: i64,
        code: ErrorCode,
        message: String,
    },
}

#[derive(Debug, Clone)]
pub struct SessionReducer {
    pub session_id: String,
    pub generation: i64,
    pub snapshot: PlayerSnapshot,
}

impl SessionReducer {
    pub fn new(session_id: impl Into<String>, generation: i64) -> Self {
        Self {
            session_id: session_id.into(),
            generation,
            snapshot: PlayerSnapshot::default(),
        }
    }

    pub fn bump_generation(&mut self) {
        self.generation += 1;
        self.snapshot.state = PlaybackState::Recovering;
        self.snapshot.file_loaded = false;
        self.snapshot.vo_configured = false;
        self.snapshot.eof_reached = false;
        self.snapshot.tracks.clear();
        self.snapshot.chapters.clear();
    }

    /// 应用一个信号。`generation` 小于当前值时丢弃（返回空事件列表）。
    pub fn apply(&mut self, generation: i64, signal: PlaybackSignal) -> Vec<PlaybackEvent> {
        if generation < self.generation {
            return Vec::new();
        }
        let mut events = Vec::new();
        let s = &mut self.snapshot;
        let terminal = matches!(
            s.state,
            PlaybackState::Ended | PlaybackState::Failed | PlaybackState::Crashed
        );

        match signal {
            PlaybackSignal::Position { position_ms } => {
                if terminal || position_ms < 0 {
                    return events;
                }
                if s.position_ms != position_ms {
                    s.position_ms = position_ms;
                    events.push(self.position_event());
                }
            }
            PlaybackSignal::Duration { duration_ms } => {
                if !terminal && s.duration_ms != duration_ms {
                    s.duration_ms = duration_ms;
                    events.push(self.snapshot_event());
                }
            }
            PlaybackSignal::Pause { paused } => {
                if terminal {
                    return events;
                }
                if s.paused != paused || matches!(s.state, PlaybackState::Loading) {
                    s.paused = paused;
                    if s.file_loaded {
                        s.state = if paused {
                            PlaybackState::Paused
                        } else {
                            PlaybackState::Playing
                        };
                    }
                    events.push(self.snapshot_event());
                }
            }
            PlaybackSignal::EofReached { reached } => {
                if reached {
                    if s.state == PlaybackState::Ended && s.eof_reached {
                        return events;
                    }
                    s.eof_reached = true;
                    s.state = PlaybackState::Ended;
                    events.push(self.snapshot_event());
                    events.push(PlaybackEvent::Ended {
                        session_id: self.session_id.clone(),
                        generation: self.generation,
                        reason: EndReason::Eof,
                    });
                } else if s.eof_reached != reached {
                    s.eof_reached = reached;
                    events.push(self.snapshot_event());
                }
            }
            PlaybackSignal::VoConfigured { configured } => {
                if s.vo_configured != configured {
                    s.vo_configured = configured;
                    events.push(self.snapshot_event());
                }
            }
            PlaybackSignal::Volume { volume } => {
                let v = volume.clamp(0.0, 130.0);
                if (s.volume - v).abs() > f32::EPSILON {
                    s.volume = v;
                    events.push(self.snapshot_event());
                }
            }
            PlaybackSignal::Mute { muted } => {
                if s.muted != muted {
                    s.muted = muted;
                    events.push(self.snapshot_event());
                }
            }
            PlaybackSignal::Speed { speed } => {
                let v = speed.clamp(0.25, 4.0);
                if (s.speed - v).abs() > f32::EPSILON {
                    s.speed = v;
                    events.push(self.snapshot_event());
                }
            }
            PlaybackSignal::Fullscreen { fullscreen } => {
                if s.fullscreen != fullscreen {
                    s.fullscreen = fullscreen;
                    events.push(self.snapshot_event());
                }
            }
            PlaybackSignal::Tracks { tracks } => {
                if s.tracks != tracks {
                    s.tracks = tracks;
                    events.push(PlaybackEvent::Tracks {
                        session_id: self.session_id.clone(),
                        generation: self.generation,
                        tracks: s.tracks.clone(),
                    });
                }
            }
            PlaybackSignal::Chapters { chapters } => {
                if s.chapters != chapters {
                    s.chapters = chapters;
                    events.push(self.snapshot_event());
                }
            }
            PlaybackSignal::FileLoaded => {
                if !s.file_loaded && !terminal {
                    s.file_loaded = true;
                    s.state = if s.paused {
                        PlaybackState::Paused
                    } else {
                        PlaybackState::Playing
                    };
                    events.push(self.snapshot_event());
                }
            }
            PlaybackSignal::EndFile { reason } => {
                if !terminal {
                    s.state = PlaybackState::Ended;
                    events.push(PlaybackEvent::Ended {
                        session_id: self.session_id.clone(),
                        generation: self.generation,
                        reason,
                    });
                }
            }
            PlaybackSignal::Crash => {
                if !terminal {
                    s.state = PlaybackState::Crashed;
                    events.push(self.snapshot_event());
                }
            }
            PlaybackSignal::RecoveryStarted => {
                s.state = PlaybackState::Recovering;
                events.push(self.snapshot_event());
            }
            PlaybackSignal::RecoveryFailed { code, message } => {
                s.state = PlaybackState::Failed;
                events.push(PlaybackEvent::Error {
                    session_id: self.session_id.clone(),
                    generation: self.generation,
                    code,
                    message,
                });
            }
        }
        events
    }

    fn snapshot_event(&self) -> PlaybackEvent {
        PlaybackEvent::Snapshot {
            session_id: self.session_id.clone(),
            generation: self.generation,
            state: self.snapshot.clone(),
        }
    }

    fn position_event(&self) -> PlaybackEvent {
        PlaybackEvent::Position {
            session_id: self.session_id.clone(),
            generation: self.generation,
            position_ms: self.snapshot.position_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_property_change_is_idempotent() {
        let mut r = SessionReducer::new("s1", 1);
        let e1 = r.apply(1, PlaybackSignal::Position { position_ms: 1000 });
        let e2 = r.apply(1, PlaybackSignal::Position { position_ms: 1000 });
        assert_eq!(e1.len(), 1);
        assert!(e2.is_empty());
    }

    #[test]
    fn old_generation_is_dropped() {
        let mut r = SessionReducer::new("s1", 2);
        let events = r.apply(1, PlaybackSignal::Position { position_ms: 500 });
        assert!(events.is_empty());
        assert_eq!(r.snapshot.position_ms, 0);
    }

    #[test]
    fn file_loaded_twice_emits_once() {
        let mut r = SessionReducer::new("s1", 1);
        let first = r.apply(1, PlaybackSignal::FileLoaded);
        let second = r.apply(1, PlaybackSignal::FileLoaded);
        assert_eq!(first.len(), 1);
        assert!(second.is_empty());
        assert_eq!(r.snapshot.state, PlaybackState::Playing);
    }

    #[test]
    fn pause_toggles_state_after_load() {
        let mut r = SessionReducer::new("s1", 1);
        r.apply(1, PlaybackSignal::FileLoaded);
        r.apply(1, PlaybackSignal::Pause { paused: true });
        assert_eq!(r.snapshot.state, PlaybackState::Paused);
        r.apply(1, PlaybackSignal::Pause { paused: false });
        assert_eq!(r.snapshot.state, PlaybackState::Playing);
    }

    #[test]
    fn eof_reached_marks_ended_and_emits_once() {
        let mut r = SessionReducer::new("s1", 1);
        r.apply(1, PlaybackSignal::FileLoaded);
        r.apply(
            1,
            PlaybackSignal::Duration {
                duration_ms: Some(20_000),
            },
        );
        r.apply(
            1,
            PlaybackSignal::Position {
                position_ms: 19_917,
            },
        );
        let first = r.apply(1, PlaybackSignal::EofReached { reached: true });
        assert_eq!(r.snapshot.state, PlaybackState::Ended);
        assert!(r.snapshot.eof_reached);
        assert!(first.iter().any(|e| matches!(
            e,
            PlaybackEvent::Ended {
                reason: EndReason::Eof,
                ..
            }
        )));
        assert!(
            first
                .iter()
                .any(|e| matches!(e, PlaybackEvent::Snapshot { .. })),
            "应同时推送终态快照"
        );
        // 重复到达的 eof-reached 不重复广播。
        let second = r.apply(1, PlaybackSignal::EofReached { reached: true });
        assert!(second.is_empty());
        // 终态后位置事件不再改变状态。
        let pos = r.apply(1, PlaybackSignal::Position { position_ms: 1000 });
        assert!(pos.is_empty());
        assert_eq!(r.snapshot.position_ms, 19_917);
    }

    #[test]
    fn terminal_state_ignores_further_position() {
        let mut r = SessionReducer::new("s1", 1);
        r.apply(
            1,
            PlaybackSignal::EndFile {
                reason: EndReason::Eof,
            },
        );
        let events = r.apply(1, PlaybackSignal::Position { position_ms: 9999 });
        assert!(events.is_empty());
        assert_eq!(r.snapshot.state, PlaybackState::Ended);
    }

    #[test]
    fn crash_then_recovery_failed() {
        let mut r = SessionReducer::new("s1", 1);
        r.apply(1, PlaybackSignal::FileLoaded);
        r.apply(1, PlaybackSignal::Crash);
        assert_eq!(r.snapshot.state, PlaybackState::Crashed);
        let ev = r.apply(
            1,
            PlaybackSignal::RecoveryFailed {
                code: ErrorCode::MpvCrashed,
                message: "x".into(),
            },
        );
        assert_eq!(r.snapshot.state, PlaybackState::Failed);
        assert!(matches!(ev.first(), Some(PlaybackEvent::Error { .. })));
    }

    #[test]
    fn tracks_change_emits_tracks_event() {
        let mut r = SessionReducer::new("s1", 1);
        let tracks = vec![TrackInfo {
            id: 1,
            kind: TrackKind::Audio,
            codec: Some("aac".into()),
            language: Some("zh".into()),
            title: None,
            selected: true,
            default_track: true,
            external: false,
        }];
        let ev = r.apply(
            1,
            PlaybackSignal::Tracks {
                tracks: tracks.clone(),
            },
        );
        assert!(matches!(ev.first(), Some(PlaybackEvent::Tracks { .. })));
        let ev2 = r.apply(1, PlaybackSignal::Tracks { tracks });
        assert!(ev2.is_empty());
    }
}
