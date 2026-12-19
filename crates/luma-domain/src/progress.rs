//! 进度与完成判定。播放位置是 Rust 已确认的状态，不是前端计时器推算值。

pub const COMPLETION_RATIO: f64 = 0.95;
pub const SHORT_FILM_MS: i64 = 30_000;
pub const SHORT_FILM_TAIL_MS: i64 = 2_000;
pub const RESUME_TAIL_RESET_MS: i64 = 20_000;

/// 默认 `duration > 0 && position >= 95%`，或明确收到 `eof-reached`。
/// 小于 30 s 的短片用 `max(95%, duration - 2s)`。
pub fn is_completed(position_ms: i64, duration_ms: Option<i64>, eof: bool) -> bool {
    if eof {
        return true;
    }
    let Some(duration) = duration_ms else {
        return false;
    };
    if duration <= 0 || position_ms <= 0 {
        return false;
    }
    let ratio = position_ms as f64 / duration as f64;
    let threshold = if duration < SHORT_FILM_MS {
        let tail = (duration - SHORT_FILM_TAIL_MS) as f64 / duration as f64;
        COMPLETION_RATIO.max(tail)
    } else {
        COMPLETION_RATIO
    };
    ratio >= threshold
}

/// 切换版本时的续播位置：旧进度位于片尾 20 s 内且未完成时从 0 开始，否则按毫秒恢复并 clamp。
pub fn resume_position_ms(
    saved_ms: i64,
    completed: bool,
    old_duration_ms: Option<i64>,
    new_duration_ms: Option<i64>,
) -> i64 {
    if completed {
        return 0;
    }
    let mut position = saved_ms.max(0);
    if let (Some(old), Some(new)) = (old_duration_ms, new_duration_ms) {
        if old > 0 && position >= old - RESUME_TAIL_RESET_MS {
            return 0;
        }
        if new > 0 && position > new - SHORT_FILM_TAIL_MS {
            position = (new - SHORT_FILM_TAIL_MS).max(0);
        }
    }
    position
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_at_95_percent() {
        assert!(!is_completed(940_000, Some(1_000_000), false));
        assert!(is_completed(950_000, Some(1_000_000), false));
        assert!(is_completed(10, Some(1_000_000), true));
    }

    #[test]
    fn unknown_duration_is_not_completed() {
        assert!(!is_completed(10_000, None, false));
        assert!(!is_completed(10_000, Some(0), false));
    }

    #[test]
    fn short_film_uses_tail_rule() {
        // 20s 短片：阈值 max(95%, (20-2)/20=90%) = 95%
        assert!(!is_completed(18_000, Some(20_000), false));
        assert!(is_completed(19_000, Some(20_000), false));
        // 10s 短片：阈值 max(95%, 80%) = 95%
        assert!(!is_completed(9_000, Some(10_000), false));
        assert!(is_completed(9_600, Some(10_000), false));
    }

    #[test]
    fn resume_resets_near_end() {
        assert_eq!(
            resume_position_ms(1_990_000, false, Some(2_000_000), Some(2_000_000)),
            0
        );
        assert_eq!(
            resume_position_ms(500_000, false, Some(2_000_000), Some(2_000_000)),
            500_000
        );
        assert_eq!(
            resume_position_ms(500_000, true, Some(2_000_000), Some(2_000_000)),
            0
        );
    }

    #[test]
    fn resume_clamps_to_new_duration() {
        assert_eq!(
            resume_position_ms(1_000_000, false, Some(2_000_000), Some(900_000)),
            898_000
        );
        assert_eq!(resume_position_ms(-5, false, None, None), 0);
    }
}
