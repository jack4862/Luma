//! 应用设置与功能开关。设置由 Rust 持久化（`app_settings`），前端只读投影。

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// 快捷键绑定：动作标识 → 规范化的按键令牌（如 `Space`、`Shift+ArrowLeft`、`KeyF`）。
/// 空字符串表示用户主动解绑。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutBinding {
    pub action: String,
    pub key: String,
}

/// 已知快捷键动作及默认绑定（顺序即设置页展示顺序）。
pub const SHORTCUT_DEFAULTS: &[(&str, &str)] = &[
    ("toggle_pause", "Space"),
    ("seek_backward", "ArrowLeft"),
    ("seek_forward", "ArrowRight"),
    ("seek_backward_large", "Shift+ArrowLeft"),
    ("seek_forward_large", "Shift+ArrowRight"),
    ("volume_up", "ArrowUp"),
    ("volume_down", "ArrowDown"),
    ("mute", "KeyM"),
    ("fullscreen", "KeyF"),
    ("subtitles", "KeyC"),
    ("info", "Tab"),
    ("cycle_aspect", "KeyZ"),
    ("zoom_in", "Equal"),
    ("zoom_out", "Minus"),
    ("zoom_reset", "Digit0"),
];

pub const PICTURE_MODES: &[&str] = &["fit", "fill", "stretch", "ratio16x9", "ratio4x3"];
pub const OVERLAY_TIME_MODES: &[&str] = &["total", "remaining"];
pub const RESUME_MODES: &[&str] = &["resume", "restart"];
pub const CLICK_ACTIONS: &[&str] = &["toggle_pause", "none"];
pub const DOUBLE_CLICK_ACTIONS: &[&str] = &["fullscreen", "toggle_pause", "none"];
/// 元数据来源：`auto`（有 TMDB 凭据用 TMDB，否则免费公开源）/ `tmdb` / `public`。
pub const METADATA_SOURCES: &[&str] = &["auto", "tmdb", "public"];

pub fn default_shortcuts() -> Vec<ShortcutBinding> {
    SHORTCUT_DEFAULTS
        .iter()
        .map(|(action, key)| ShortcutBinding {
            action: (*action).into(),
            key: (*key).into(),
        })
        .collect()
}

/// 规范化单个按键令牌：去空白、统一修饰键名与常见别名，修饰键按 Ctrl/Alt/Shift/Meta 排序。
pub fn canonical_shortcut(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let parts: Vec<&str> = trimmed
        .split('+')
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        return String::new();
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut meta = false;
    for part in &parts[..parts.len() - 1] {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" | "option" => alt = true,
            "shift" => shift = true,
            "meta" | "win" | "super" | "cmd" | "command" => meta = true,
            _ => {}
        }
    }
    let mut code = parts[parts.len() - 1].to_string();
    if code.chars().count() > 48 {
        code.truncate(48);
    }
    let lower = code.to_ascii_lowercase();
    let aliases = [
        ("spacebar", "Space"),
        ("space", "Space"),
        ("esc", "Escape"),
        ("escape", "Escape"),
        ("return", "Enter"),
        ("enter", "Enter"),
        ("del", "Delete"),
        ("delete", "Delete"),
        ("backspace", "Backspace"),
        ("tab", "Tab"),
        ("plus", "Equal"),
        ("equal", "Equal"),
        ("minus", "Minus"),
        ("-", "Minus"),
        ("=", "Equal"),
        ("arrowleft", "ArrowLeft"),
        ("left", "ArrowLeft"),
        ("arrowright", "ArrowRight"),
        ("right", "ArrowRight"),
        ("arrowup", "ArrowUp"),
        ("up", "ArrowUp"),
        ("arrowdown", "ArrowDown"),
        ("down", "ArrowDown"),
        ("home", "Home"),
        ("end", "End"),
        ("pageup", "PageUp"),
        ("pagedown", "PageDown"),
    ];
    let mut matched = false;
    for (alias, mapped) in aliases {
        if lower == alias {
            code = mapped.to_string();
            matched = true;
            break;
        }
    }
    if !matched && lower.len() == 4 && lower.starts_with("key") {
        let ch = lower.as_bytes()[3] as char;
        if ch.is_ascii_alphabetic() {
            code = format!("Key{}", ch.to_ascii_uppercase());
        }
    } else if !matched && lower.len() == 6 && lower.starts_with("digit") {
        let ch = lower.as_bytes()[5] as char;
        if ch.is_ascii_digit() {
            code = format!("Digit{ch}");
        }
    } else if !matched {
        let is_fkey = lower.starts_with('f')
            && lower.len() <= 3
            && lower[1..].chars().all(|c| c.is_ascii_digit())
            && lower.len() >= 2;
        if is_fkey {
            code = lower.to_ascii_uppercase();
        }
    }
    if !matched && code.chars().count() == 1 {
        let ch = code.chars().next().unwrap();
        if ch.is_ascii_alphabetic() {
            code = format!("Key{}", ch.to_ascii_uppercase());
        } else if ch.is_ascii_digit() {
            code = format!("Digit{ch}");
        } else if ch == ' ' {
            code = "Space".into();
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(4);
    if ctrl {
        out.push("Ctrl".into());
    }
    if alt {
        out.push("Alt".into());
    }
    if shift {
        out.push("Shift".into());
    }
    if meta {
        out.push("Meta".into());
    }
    out.push(code);
    out.join("+")
}

/// 补齐缺失动作、清理非法值、拒绝重复绑定（冲突项回退默认，默认仍冲突则解绑）。
pub fn normalize_shortcuts(bindings: Vec<ShortcutBinding>) -> Vec<ShortcutBinding> {
    let mut provided: HashMap<String, String> = HashMap::new();
    for binding in bindings {
        let action = binding.action.trim().to_string();
        if action.is_empty() {
            continue;
        }
        provided.insert(action, canonical_shortcut(&binding.key));
    }
    let mut used: HashSet<String> = HashSet::new();
    // 第一轮：未被用户改动的动作先占用默认键，避免用户把某个动作改到别人的默认键上。
    for (action, default_key) in SHORTCUT_DEFAULTS {
        if !provided.contains_key(*action) {
            let token = canonical_shortcut(default_key);
            if !token.is_empty() {
                used.insert(token);
            }
        }
    }
    let mut out = Vec::with_capacity(SHORTCUT_DEFAULTS.len());
    for (action, default_key) in SHORTCUT_DEFAULTS {
        let user_value = provided.remove(*action);
        let Some(mut token) = user_value else {
            // 未改动：沿用默认绑定（已在第一轮预留）。
            out.push(ShortcutBinding {
                action: (*action).into(),
                key: canonical_shortcut(default_key),
            });
            continue;
        };
        if !token.is_empty() && used.contains(&token) {
            let fallback = canonical_shortcut(default_key);
            token = if !fallback.is_empty() && !used.contains(&fallback) {
                fallback
            } else {
                String::new()
            };
        }
        if !token.is_empty() {
            used.insert(token.clone());
        }
        out.push(ShortcutBinding {
            action: (*action).into(),
            key: token,
        });
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub volume: f32,
    pub muted: bool,
    pub speed: f32,
    pub subtitle_language: String,
    pub preferred_audio_language: String,
    pub tmdb_language: String,
    pub tmdb_enabled: bool,
    /// 元数据来源选择：`auto` / `tmdb` / `public`（默认自动：未配置 TMDB 凭据时使用免密钥公开源）。
    pub metadata_source: String,
    pub ai_enabled: bool,
    pub telemetry_enabled: bool,
    pub auto_update_enabled: bool,
    pub theme: String,
    /// 渲染与硬解能力配置：`auto-safe`（默认）/ `gpu` / `software`。
    pub video_output: String,
    pub image_cache_max_bytes: i64,
    pub image_cache_max_items: i64,
    pub offline_grace_hours: i64,
    pub offline_grace_scans: i64,
    pub scan_ignore_extensions: Vec<String>,
    /// 画面显示模式：`fit`（保持比例适应）/ `fill`（铺满裁剪）/ `stretch`（拉伸填充）/ `ratio16x9` / `ratio4x3`。
    pub picture_mode: String,
    /// 画面缩放百分比（50–200）。
    pub zoom_percent: i64,
    /// 字幕字号（24–96）。
    pub subtitle_font_size: i64,
    /// 字幕垂直位置（0–100，越大越靠下）。
    pub subtitle_position: i64,
    /// 控制层自动隐藏延迟（毫秒，1000–15000）。
    pub overlay_auto_hide_ms: i64,
    /// 控制层时间显示：`total`（已播/总长）或 `remaining`（剩余时间）。
    pub overlay_time_mode: String,
    /// 快捷键绑定（已规范化，覆盖全部已知动作）。
    pub shortcuts: Vec<ShortcutBinding>,
    /// 快进/快退步长（秒）。
    pub seek_small_seconds: i64,
    pub seek_large_seconds: i64,
    /// 音量快捷键步进（百分比）。
    pub volume_step: i64,
    /// 起播位置：`resume`（续播）/ `restart`（总是从头）。
    pub resume_mode: String,
    /// 全屏时按 Esc 直接退出全屏。
    pub fullscreen_esc_exits: bool,
    /// 单击画面：`toggle_pause` / `none`。
    pub click_action: String,
    /// 双击画面：`fullscreen` / `toggle_pause` / `none`。
    pub double_click_action: String,
    /// 起播时自动打开播放信息面板（Tab）。
    pub show_info_on_start: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            volume: 100.0,
            muted: false,
            speed: 1.0,
            subtitle_language: "zh".into(),
            preferred_audio_language: "zh".into(),
            tmdb_language: "zh-CN".into(),
            tmdb_enabled: true,
            metadata_source: "auto".into(),
            ai_enabled: false,
            telemetry_enabled: false,
            auto_update_enabled: false,
            theme: "ink".into(),
            video_output: "auto-safe".into(),
            image_cache_max_bytes: 1_500_000_000,
            image_cache_max_items: 1_200,
            offline_grace_hours: 24,
            offline_grace_scans: 3,
            scan_ignore_extensions: vec![
                "part".into(),
                "tmp".into(),
                "crdownload".into(),
                "downloading".into(),
            ],
            picture_mode: "fit".into(),
            zoom_percent: 100,
            subtitle_font_size: 55,
            subtitle_position: 100,
            overlay_auto_hide_ms: 2500,
            overlay_time_mode: "total".into(),
            shortcuts: default_shortcuts(),
            seek_small_seconds: 10,
            seek_large_seconds: 30,
            volume_step: 5,
            resume_mode: "resume".into(),
            fullscreen_esc_exits: true,
            click_action: "toggle_pause".into(),
            double_click_action: "fullscreen".into(),
            show_info_on_start: false,
        }
    }
}

impl AppSettings {
    /// 把播放器相关设置钳制到合法范围并规范化枚举与快捷键。
    /// 应用层在每次保存前调用；直接反序列化的旧数据也能安全使用默认值。
    pub fn normalize_player_fields(&mut self) {
        self.volume = self.volume.clamp(0.0, 130.0);
        self.speed = self.speed.clamp(0.25, 4.0);
        if !matches!(self.video_output.as_str(), "auto-safe" | "gpu" | "software") {
            self.video_output = "auto-safe".into();
        }
        if !PICTURE_MODES.contains(&self.picture_mode.as_str()) {
            self.picture_mode = "fit".into();
        }
        self.zoom_percent = self.zoom_percent.clamp(50, 200);
        self.subtitle_font_size = self.subtitle_font_size.clamp(24, 96);
        self.subtitle_position = self.subtitle_position.clamp(0, 100);
        self.overlay_auto_hide_ms = self.overlay_auto_hide_ms.clamp(1000, 15000);
        if !OVERLAY_TIME_MODES.contains(&self.overlay_time_mode.as_str()) {
            self.overlay_time_mode = "total".into();
        }
        self.seek_small_seconds = self.seek_small_seconds.clamp(1, 120);
        self.seek_large_seconds = self.seek_large_seconds.clamp(1, 600);
        self.volume_step = self.volume_step.clamp(1, 20);
        if !RESUME_MODES.contains(&self.resume_mode.as_str()) {
            self.resume_mode = "resume".into();
        }
        if !CLICK_ACTIONS.contains(&self.click_action.as_str()) {
            self.click_action = "toggle_pause".into();
        }
        if !DOUBLE_CLICK_ACTIONS.contains(&self.double_click_action.as_str()) {
            self.double_click_action = "fullscreen".into();
        }
        self.shortcuts = normalize_shortcuts(std::mem::take(&mut self.shortcuts));
    }

    /// 规范化元数据来源与语言：非法来源回退 `auto`，空白语言回退 `zh-CN`。
    pub fn normalize_metadata_fields(&mut self) {
        let source = self.metadata_source.trim().to_ascii_lowercase();
        self.metadata_source = if METADATA_SOURCES.contains(&source.as_str()) {
            source
        } else {
            "auto".into()
        };
        if self.tmdb_language.trim().is_empty() {
            self.tmdb_language = "zh-CN".into();
        }
    }
}

/// 功能开关：默认值随发布渠道不同；关闭必须走真实降级路径。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FeatureFlags {
    /// `b` = mpv 自有窗口 + 透明控制窗；`a` = `--wid` 子窗口（实验）。
    pub player_surface: String,
    pub persistent_jobs: bool,
    pub tmdb_enabled: bool,
    pub overlay_v2: bool,
    pub auto_update: bool,
    pub ai_enrichment: bool,
    pub vector_index: bool,
}

impl Default for FeatureFlags {
    fn default() -> Self {
        Self {
            player_surface: "b".into(),
            persistent_jobs: true,
            tmdb_enabled: true,
            overlay_v2: true,
            auto_update: false,
            ai_enrichment: true,
            vector_index: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_offline_safe() {
        let s = AppSettings::default();
        assert!(!s.ai_enabled);
        assert!(!s.telemetry_enabled);
        assert!(!s.auto_update_enabled);
        assert_eq!(s.tmdb_language, "zh-CN");
        assert_eq!(s.metadata_source, "auto");
        assert_eq!(s.picture_mode, "fit");
        assert_eq!(s.zoom_percent, 100);
        assert_eq!(s.overlay_auto_hide_ms, 2500);
        assert_eq!(s.shortcuts.len(), SHORTCUT_DEFAULTS.len());
    }

    #[test]
    fn settings_roundtrip_with_unknown_fields_ignored() {
        let json = r#"{"volume":50.0,"unknownField":1}"#;
        let s: AppSettings = serde_json::from_str(json).unwrap();
        assert_eq!(s.volume, 50.0);
        assert_eq!(s.theme, "ink");
        // 旧数据没有播放器设置字段时使用默认值。
        assert_eq!(s.picture_mode, "fit");
        assert_eq!(s.shortcuts.len(), SHORTCUT_DEFAULTS.len());
    }

    #[test]
    fn normalize_metadata_fields_falls_back_to_auto() {
        let mut s = AppSettings {
            metadata_source: "  PUBLIC ".into(),
            tmdb_language: "  ".into(),
            ..AppSettings::default()
        };
        s.normalize_metadata_fields();
        assert_eq!(s.metadata_source, "public");
        assert_eq!(s.tmdb_language, "zh-CN");

        s.metadata_source = "unknown".into();
        s.normalize_metadata_fields();
        assert_eq!(s.metadata_source, "auto");

        // 旧数据缺少 metadataSource 字段时使用默认 auto。
        let old: AppSettings = serde_json::from_str(r#"{"volume":80.0}"#).unwrap();
        assert_eq!(old.metadata_source, "auto");
    }

    #[test]
    fn flags_default_to_surface_b() {
        assert_eq!(FeatureFlags::default().player_surface, "b");
    }

    #[test]
    fn canonical_shortcut_normalizes_aliases_and_modifier_order() {
        assert_eq!(canonical_shortcut(" space "), "Space");
        assert_eq!(canonical_shortcut("shift+arrowleft"), "Shift+ArrowLeft");
        assert_eq!(canonical_shortcut("alt+tab"), "Alt+Tab");
        assert_eq!(canonical_shortcut("f12"), "F12");
        assert_eq!(canonical_shortcut("Shift+Ctrl+m"), "Ctrl+Shift+KeyM");
        assert_eq!(canonical_shortcut("="), "Equal");
        assert_eq!(canonical_shortcut(""), "");
    }

    #[test]
    fn normalize_shortcuts_fills_missing_and_resolves_conflicts() {
        let input = vec![
            ShortcutBinding {
                action: "mute".into(),
                key: "KeyF".into(),
            },
            ShortcutBinding {
                action: "unknown_action".into(),
                key: "KeyQ".into(),
            },
        ];
        let out = normalize_shortcuts(input);
        assert_eq!(out.len(), SHORTCUT_DEFAULTS.len());
        let get = |action: &str| {
            out.iter()
                .find(|b| b.action == action)
                .map(|b| b.key.clone())
                .unwrap()
        };
        // mute 与 fullscreen 默认冲突 → mute 回退到默认 KeyM，fullscreen 保持 KeyF
        assert_eq!(get("mute"), "KeyM");
        assert_eq!(get("fullscreen"), "KeyF");
        assert_eq!(get("info"), "Tab");
        assert!(out.iter().all(|b| b.action != "unknown_action"));
    }

    #[test]
    fn normalize_player_fields_clamps_out_of_range_values() {
        let mut s = AppSettings {
            picture_mode: "bogus".into(),
            zoom_percent: 999,
            subtitle_font_size: 1,
            subtitle_position: 200,
            overlay_auto_hide_ms: 10,
            overlay_time_mode: "x".into(),
            seek_small_seconds: 0,
            seek_large_seconds: 9999,
            volume_step: 0,
            resume_mode: "x".into(),
            click_action: "x".into(),
            double_click_action: "x".into(),
            shortcuts: vec![],
            ..AppSettings::default()
        };
        s.normalize_player_fields();
        assert_eq!(s.picture_mode, "fit");
        assert_eq!(s.zoom_percent, 200);
        assert_eq!(s.subtitle_font_size, 24);
        assert_eq!(s.subtitle_position, 100);
        assert_eq!(s.overlay_auto_hide_ms, 1000);
        assert_eq!(s.overlay_time_mode, "total");
        assert_eq!(s.seek_small_seconds, 1);
        assert_eq!(s.seek_large_seconds, 600);
        assert_eq!(s.volume_step, 1);
        assert_eq!(s.resume_mode, "resume");
        assert_eq!(s.click_action, "toggle_pause");
        assert_eq!(s.double_click_action, "fullscreen");
        assert_eq!(s.shortcuts.len(), SHORTCUT_DEFAULTS.len());
    }
}
