//! 契约测试：`main.rs` 注册的命令必须与 `luma_ipc::COMMANDS` 白名单完全一致。
//!
//! 任何新增/删除命令都必须同时更新两处，否则本测试失败。

use std::collections::BTreeSet;

fn registered_commands() -> BTreeSet<String> {
    let source = include_str!("../src/main.rs");
    source
        .lines()
        .filter_map(|line| line.trim().strip_prefix("commands::"))
        .filter_map(|rest| rest.split(',').next())
        .map(|name| name.trim().to_string())
        .filter(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        .collect()
}

#[test]
fn registered_commands_match_whitelist() {
    let registered = registered_commands();
    let whitelist: BTreeSet<String> = luma_ipc::COMMANDS.iter().map(|s| s.to_string()).collect();

    let missing: Vec<&String> = whitelist.difference(&registered).collect();
    let extra: Vec<&String> = registered.difference(&whitelist).collect();

    assert!(
        missing.is_empty() && extra.is_empty(),
        "命令注册与白名单不一致：缺少 {missing:?}，多余 {extra:?}"
    );
}

#[test]
fn whitelist_has_no_duplicates() {
    let mut seen = BTreeSet::new();
    for name in luma_ipc::COMMANDS {
        assert!(seen.insert(*name), "白名单存在重复命令：{name}");
    }
    assert!(luma_ipc::COMMANDS.len() >= 30, "命令数量少于预期");
}
