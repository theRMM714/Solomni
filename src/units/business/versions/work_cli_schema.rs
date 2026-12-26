//! 目的：`solomni work --schema` 的结构化命令契约——CLI 解析器与帮助的机器可读投影。
//! 管：每条 work 子命令的 id / 摘要 / 用法 / 参数（类型、必填、缺省、枚举、位置）。
//! 不管：解析与执行（在 cli.rs）；工作区业务（在 service / local）。
//! 联动：cli.rs 在 --schema 分支调用本表；改动命令或参数时同时改这里与 cli.rs 的解析。

use serde_json::{Value, json};

fn string(desc: &str) -> Value {
    json!({ "type": "string", "required": false, "desc": desc })
}

fn required_string(desc: &str) -> Value {
    json!({ "type": "string", "required": true, "desc": desc })
}

fn string_array(desc: &str, required: bool, rest: bool) -> Value {
    json!({ "type": "array", "required": required, "desc": desc, "items": { "type": "string" }, "rest": rest })
}

fn bool_param(desc: &str) -> Value {
    json!({ "type": "boolean", "required": false, "desc": desc })
}

fn command_doc(
    id: &str,
    summary: &str,
    usage: &str,
    params: Value,
    json_fields: Option<&str>,
) -> Value {
    let mut doc = json!({
        "id": id,
        "command": format!("solomni work {id}"),
        "summary": summary,
        "usage": usage,
        "params": params,
        "exit_codes": { "0": "成功", "1": "执行失败", "2": "用法错误" },
        "options": {
            "--home": { "type": "string", "desc": ".work 实例目录（省略 = 当前目录/.work）" },
            "--json": { "type": "boolean", "desc": "执行结果以 JSON 回执输出（保留原义；与 --schema 分工）" },
            "--help": { "type": "boolean", "desc": "文本帮助" },
            "--schema": { "type": "boolean", "desc": "只输出这份结构化契约，不执行" }
        }
    });
    if let Some(fields) = json_fields {
        doc["json"] = json!(fields);
    }
    doc["help"] = json!(format!(
        "solomni work {id}\n{summary}\n\n{}",
        super::work_cli::help_text()
    ));
    doc
}

/// 目的：一条 work 子命令的 schema；root 省略时返回顶层命令索引。
pub(crate) fn schema(command: Option<&str>) -> Result<Value, String> {
    let Some(name) = command else {
        return Ok(root());
    };
    let (summary, usage, params, json_fields) = match name {
        "init" => (
            "在本分支目录建 .work 实例",
            "solomni work init [root] [--root <目录>]",
            json!({
                "root": { "type": "string", "required": false, "positional": 1, "desc": "本分支根目录（省略 = 当前目录）；也可用 --root 给" }
            }),
            None,
        ),
        "set-upstream" => (
            "把另一个分支的 .work（或含 .work 的工作根）设为上游",
            "solomni work set-upstream <上游 .work 地址>",
            json!({ "upstream": required_string("上游 .work 地址（或包含 .work 的工作根）") }),
            None,
        ),
        "info" => (
            "显示实例、根、上游与提交头",
            "solomni work info",
            json!({}),
            None,
        ),
        "status" => (
            "本分支 / 暂存 / 工作树 / 上游状态",
            "solomni work status",
            json!({}),
            None,
        ),
        "add" => (
            "暂存文件或目录；不存在的受管路径 = 暂存删除",
            "solomni work add <路径…>",
            json!({ "paths": string_array("要暂存的路径（可多个）；不存在的受管路径 = 暂存删除", true, true) }),
            None,
        ),
        "commit" => (
            "提交暂存区；--author 指定作者",
            "solomni work commit --message <说明> [--author <作者>]",
            json!({
                "message": { "type": "string", "required": true, "non_empty": true, "flag": "--message", "alias": "-m", "desc": "提交说明（一句话说清这次改了什么）" },
                "author": string("提交作者（省略 = SOLOMNI_WORK_AUTHOR，再缺省 user）")
            }),
            Some("CommitReport: {id, changes}"),
        ),
        "push" => (
            "把本分支本地提交重放到上游并更新上游",
            "solomni work push",
            json!({}),
            Some("PushReport: {upstream_head, replayed, changes, unpushed}"),
        ),
        "pull" => (
            "把上游变化合并进本分支，保留本地提交",
            "solomni work pull",
            json!({}),
            Some("PullReport: {local_head, upstream_head, replayed, aligned}"),
        ),
        "history" => (
            "把当前 HEAD 的连续历史重建为一个提交（子命令 squash）",
            "solomni work history squash (--all | --last N | --range BASE..TIP) --message <说明>",
            json!({
                "subcommand": { "type": "string", "required": true, "positional": 1, "values": ["squash"], "desc": "唯一子命令 squash" },
                "all": { "type": "boolean", "required": false, "flag": "--all", "desc": "合并当前 HEAD 的整条历史" },
                "last": { "type": "integer", "required": false, "flag": "--last", "min": 2, "desc": "合并最近 N 个提交" },
                "range": { "type": "string", "required": false, "flag": "--range", "desc": "BASE..TIP（排除 BASE，包含 TIP；TIP 必须是当前 HEAD）" },
                "message": { "type": "string", "required": true, "non_empty": true, "flag": "--message", "alias": "-m", "desc": "新的提交说明" }
            }),
            Some("HistorySquashReport: {previous_head, head, parent, folded}"),
        ),
        "log" => (
            "提交历史（新 → 旧，分页）",
            "solomni work log [--limit N] [--before ID]",
            json!({
                "limit": { "type": "integer", "required": false, "default": 20, "min": 1, "desc": "本页最多几条（缺省 20）" },
                "before": string("只取 id 小于它的提交（翻页用上一页最早的提交号）")
            }),
            Some("WorkLog"),
        ),
        "show" => (
            "一条提交的详情，或该提交里一个文件的预览",
            "solomni work show <提交号> [路径]",
            json!({
                "id": { "type": "string", "required": true, "non_empty": true, "positional": 1, "desc": "提交号（十进制；也接受 0x 十六进制）" },
                "path": { "type": "string", "required": false, "positional": 2, "desc": "只看该提交里这个文件的内容预览（省略 = 提交详情）" }
            }),
            Some("CommitDetail / CommitFileView"),
        ),
        "diff" => (
            "working / staged / branch / commit 四个范围的文件级差异",
            "solomni work diff [working|staged|branch|commit] [--commit ID] [路径…]",
            json!({
                "scope": { "type": "string", "required": false, "positional": 1, "default": "working", "values": ["working", "staged", "branch", "commit"], "desc": "比较范围（缺省 working）" },
                "commit": string("scope=commit 时的提交号"),
                "paths": string_array("只看这些路径（省略 = 全部）", false, true)
            }),
            Some("DiffReport"),
        ),
        "restore" => (
            "把工作树路径恢复成本分支 head",
            "solomni work restore <路径…>",
            json!({ "paths": string_array("要恢复的路径（必须在会话分支里；不在分支里的路径整次拒绝）", true, true) }),
            None,
        ),
        "ignore" => (
            "读写 .workignore 过滤名单",
            "solomni work ignore [list|add|remove] [规则…]",
            json!({
                "op": { "type": "string", "required": false, "positional": 1, "default": "list", "values": ["list", "add", "remove"], "desc": "list（缺省）/ add / remove" },
                "patterns": string_array("add / remove 的规则行（语法同 .gitignore）", false, true)
            }),
            Some("IgnoreReport"),
        ),
        "sync" => (
            "把工作树当前内容记成一条提交（不经过暂存）",
            "solomni work sync [--message <说明>] [--author <作者>] [路径…]",
            json!({
                "paths": string_array("只同步这些路径（省略 = 整棵工作树）", false, true),
                "message": { "type": "string", "required": false, "default": "同步工作树", "flag": "--message", "alias": "-m", "desc": "提交说明（缺省 = 同步工作树）" },
                "author": string("提交作者（省略 = SOLOMNI_WORK_AUTHOR，再缺省 user）")
            }),
            Some("SyncReport"),
        ),
        "clone" => (
            "把 upstream 分支的当前工作树忠实拷进 .clone/<label>，供就地跑测试；clean 删该副本",
            "solomni work clone [--label <名>] [--paths <路径>…] [--clean]",
            json!({
                "label": { "type": "string", "required": false, "default": "test", "flag": "--label", "desc": "副本名（落在 .clone/<label>；省略 = test；只允许单层名字）" },
                "paths": { "type": "array", "required": false, "rest": false, "items": { "type": "string" }, "flag": "--paths", "desc": "只拷这些上游路径（可重复；省略 = 整棵 upstream 工作树）" },
                "clean": bool_param("true = 只删该 label 的副本，不拷贝（仍要 --label）")
            }),
            Some("CloneReport: {label, dir, copied, bytes, skipped, missing, method}"),
        ),
        "version" => (
            "显示 solomni-work 的版本",
            "solomni work version",
            json!({}),
            None,
        ),
        "help" => ("显示 work 的帮助", "solomni work help", json!({}), None),
        other => return Err(format!("未知的 work 命令：{other}")),
    };
    Ok(command_doc(name, summary, usage, params, json_fields))
}

fn root() -> Value {
    let commands: Vec<Value> = [
        ("init", "在本分支目录建 .work 实例"),
        ("set-upstream", "设置上游分支"),
        ("info", "显示实例、根、上游与提交头"),
        ("status", "本分支 / 暂存 / 工作树 / 上游状态"),
        ("add", "暂存文件或目录"),
        ("commit", "提交暂存区"),
        ("push", "把本分支本地提交重放到上游"),
        ("pull", "把上游变化合并进本分支"),
        ("history", "重建当前头的历史"),
        ("log", "提交历史"),
        ("show", "一条提交的详情"),
        ("diff", "四个范围的文件级差异"),
        ("restore", "把工作树路径恢复成本分支 head"),
        ("ignore", "读写 .workignore 过滤名单"),
        ("sync", "把工作树当前内容记成一条提交"),
        ("clone", "把 upstream 工作树忠实拷进 .clone/<label>"),
        ("version", "显示版本"),
    ]
    .into_iter()
    .map(|(name, summary)| json!({ "command": format!("solomni work {name}"), "summary": summary }))
    .collect();
    let mut doc = json!({
        "command": "solomni work",
        "summary": "Solomni work —— 轻量版本控制",
        "usage": "solomni work <命令> [选项]",
        "commands": commands,
        "options": {
            "--home": { "type": "string", "desc": ".work 实例目录（省略 = 当前目录/.work）" },
            "--json": { "type": "boolean", "desc": "执行结果以 JSON 回执输出" },
            "--help": { "type": "boolean", "desc": "文本帮助" },
            "--schema": { "type": "boolean", "desc": "只输出这份结构化契约，不执行" }
        }
    });
    doc["help"] = json!(super::work_cli::help_text());
    doc
}
