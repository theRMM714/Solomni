//! 目的：从固定授予派生围栏描述符（策略在这里，机制与类型在 kernel）。
//! 管：FencePlan::for_call / for_session / standalone——把沙箱与模块事实变成可达范围；裁决卡材料（fence_ask 与选项 id）。
//! 不管：描述符自身的形状（在 kernel::contracts::fence）、裁决与回执文案（在 service/fence.rs）、平台机制（在 kernel::detail::confine）。
//! 联动：经 sandbox::api 给成员循环与协调业务用；kernel 不反向依赖本模块。

use crate::kernel::api::fence::{Access, FenceBlocked, FencePlan, Grant, NetPolicy, Reach};
use crate::kernel::api::types::Ask;
use crate::units::business::workbench::api::Bench;
use std::path::{Path, PathBuf};

/// 目的：为**一次调用**派生围栏；base 是同一会话的 for_session 结果（提供网络意图与单层只读授予）。
/// 约束：授予是固定的——shell 调用的 `home` 是 agent 私有沙箱；模块调用的 `home` 是该模块
///   userdata，agent 私有沙箱另给写授予；模块目录恒递归只读、共享区默认不进授予（提交走 work_commit）。
///   随调用变的是"这次调的是哪个模块"（该模块自己的 userdata 加进可写；它声明了
///   `fs.read: workspace` 才把共享区按只读授一次）、这次调用自己放宽的本地端口，以及模块调用
///   的 `home`。声明 `net: off` 的模块还会把这次的网络档收到 `Off`。
pub fn plan_for_call(sb: &Bench, module: Option<&str>, base: &FencePlan) -> FencePlan {
    // 模块工具进程的 HOME = 该模块私有区（模块读 HOME 下的 config.json）；
    // shell 仍用 agent 私有沙箱。模块工具的 cwd 仍是模块根，写面另加模块 userdata 与 agent 沙箱。
    let module_home = module.and_then(|id| sb.module_data.get(id)).cloned();
    let mut plan = FencePlan {
        tag: sb.agent.clone(),
        lease: sb.session.clone(),
        home: module_home.clone().unwrap_or_else(|| sb.private.clone()),
        cwd: PathBuf::new(),
        net: base.net.clone(),
        grants: base
            .paths(Access::Read, Reach::Dir)
            .into_iter()
            .map(Grant::trusted_read)
            .collect(),
    };
    plan.grants
        .extend(sb.modules.values().map(Grant::trusted_read_tree));
    if let Some(id) = module {
        // 模块声明"要读共享区"才授这一条（只读、递归）：基线里共享区对围栏进程不可达。
        if sb
            .module_access
            .get(id)
            .map(|a| a.read_workspace)
            .unwrap_or(false)
        {
            // 共享区是**工作区的**：授予算工作区（跨会话复用一份 ACE），不随这次执行写、也不随它回收。
            plan.grants.push(Grant::shared_read_tree(sb.shared.clone()));
        }
        // 声明断网的模块：这一次调用的网络档收到 Off（只能收窄，会话更宽也不放行）。
        if sb.module_access.get(id).map(|a| a.net_off).unwrap_or(false) {
            plan.net = NetPolicy::Off;
        }
        if let Some(private) = sb.module_data.get(id) {
            plan.grants
                .push(Grant::write_tree(private).with_data_scope(id));
        }
        // HOME 是模块 userdata：模块工具仍要能写 agent 沙箱（例如 `out` 参数指向工作副本）。
        if module_home.is_some() {
            plan.grants.push(Grant::write_tree(sb.private.clone()));
        }
    }
    plan.normalize();
    plan
}

/// 目的：为一个会话派生**并集围栏**——覆盖它可能签发过的全部落点，用于撤销持久授权与生命周期。
pub fn plan_for_session(sb: &Bench, net: NetPolicy) -> FencePlan {
    let mut plan = FencePlan {
        tag: sb.agent.clone(),
        lease: sb.session.clone(),
        home: sb.private.clone(),
        cwd: PathBuf::new(),
        net,
        grants: Vec::new(),
    };
    plan.grants
        .extend(sb.modules.values().map(Grant::read_tree));
    plan.grants.extend(
        sb.module_data
            .iter()
            .map(|(id, p)| Grant::write_tree(p).with_data_scope(id)),
    );
    // 有成员模块声明读共享区时，这一场会话可能签发过那条只读授予：并集里必须有它，撤销才收得干净。
    if sb.module_access.values().any(|a| a.read_workspace) {
        plan.grants.push(Grant::shared_read_tree(sb.shared.clone()));
    }
    plan.normalize();
    plan
}

/// 目的：为**常驻服务**派生模块作用域围栏——模块源码递归只读 + 私有区可写（带模块数据能力 scope）。
/// 参数：`module_root` = 模块源码根；`private` = 私有区根（`data/modules/<id>/userdata`）；`module_id` = 模块 id。
/// 约束：常驻服务没有会话 / 工作区 / 调用方 agent 上下文：不授共享区与 agent 沙箱，网络恒为 Off；
///   模块目录走按容器 SID 的只读授予（不是机器级可信基座），随实例授权生命周期回收。
///   私有区既是 home 也带 `data_scope`（Windows 按每模块数据能力收口），与 `plan_for_call` 的模块口径一致。
pub fn plan_for_service(module_root: &Path, private: Option<&Path>, module_id: &str) -> FencePlan {
    let home = private.map(Path::to_path_buf).unwrap_or_default();
    let mut plan = FencePlan {
        tag: String::new(),
        lease: String::new(),
        home,
        cwd: module_root.to_path_buf(),
        net: NetPolicy::Off,
        grants: vec![Grant::read_tree(module_root)],
    };
    if let Some(private) = private {
        plan.grants
            .push(Grant::write_tree(private).with_data_scope(module_id));
    }
    plan.normalize();
    plan
}

/// 目的：**无会话**（人直接跑一个模块工具）的围栏——模块源码递归只读 + 它的私有区可写。
/// 参数：`module_root` = 模块源码根（`modules/<id>`）；`private` = 私有区根
///   （`data/modules/<id>/userdata`，由 `content` 单元给）；`work_root` = 替代 HOME 的工作根。
/// 约束：这是模块自身进程的口径；agent 的沙箱对模块目录（含私有区）只读。
pub fn plan_standalone(
    module_root: &Path,
    private: Option<&Path>,
    work_root: Option<&Path>,
) -> FencePlan {
    let home = match work_root {
        Some(p) => p.to_path_buf(),
        None => private.map(|p| p.to_path_buf()).unwrap_or_default(),
    };
    let mut plan = FencePlan {
        tag: "user".to_string(),
        lease: String::new(),
        home,
        cwd: module_root.to_path_buf(),
        net: NetPolicy::Off,
        grants: vec![Grant::trusted_read_tree(module_root)],
    };
    // 有私有区且它没被 `home` 覆盖时，单独授一份写（模块自己的数据目录）。
    if let Some(private) = private
        && plan.home != private
    {
        plan.grants.push(Grant::write_tree(private));
    }
    plan.normalize();
    plan
}

/// 目的：必要落点授不上时给用户的选项 id——**本轮无围栏跑一次**（这一次调用按无围栏执行）。
// 这套机制只在 Windows 的容器围栏里用（unix 没有 prepare_fence 这一步）：unix 侧无使用点，如实放行死代码。
#[allow(dead_code)]
pub const OPT_FENCE_UNFENCED: &str = "fence_unfenced_once";
/// 目的：必要落点授不上时给用户的选项 id——**放弃这次调用**（不执行；没有回答也是它）。
// 这套机制只在 Windows 的容器围栏里用（unix 没有 prepare_fence 这一步）：unix 侧无使用点，如实放行死代码。
#[allow(dead_code)]
pub const OPT_FENCE_ABORT: &str = "fence_abort";

/// 目的：把"必要落点授不上"变成一条裁决（消息三段 + 选项集）——问什么、几个选项由工具层自己定。
/// 参数：`name` = 谁撞上的（agent 实例名，写进信封）；`unfenced_possible` = 无围栏跑这一次
///   **真能不能跑起来**（工作目录在不在这类事实，由调用方读盘后喂进来——domain 不读盘）。
/// 返回：`None` = **构不出可用选项**（除"放弃"外没有一条真能执行的）：调用方**不发起裁决**，
///   改为停掉这个会话 + 落一条警告（契约禁止置灰）。
// 这套机制只在 Windows 的容器围栏里用（unix 没有 prepare_fence 这一步）：unix 侧无使用点，如实放行死代码。
#[allow(dead_code)]
pub fn fence_ask(block: &FenceBlocked, name: &str, unfenced_possible: bool) -> Option<Ask> {
    if !unfenced_possible {
        return None;
    }
    Some(Ask {
        role: "tools".to_string(),
        name: name.to_string(),
        title: format!(
            "围栏的{}装不上，这次调用怎么跑？",
            crate::units::business::i18n::api::fence_part_label(block.part)
        ),
        body: "按规则不许悄悄按无围栏执行。要么这一轮破例跑一次（这次就没有容器那层强制），要么放弃这次调用。"
            .to_string(),
        detail: crate::units::business::i18n::api::fence_blocked_line(block),
        options: vec![
            (
                OPT_FENCE_UNFENCED.to_string(),
                "本轮无围栏跑一次".to_string(),
            ),
            (OPT_FENCE_ABORT.to_string(), "放弃这次调用".to_string()),
        ],
        // 没人答就是没放行：发起方按 fail-closed 收场（不执行这次调用）。
        kind: "fence".to_string(),
        payload: serde_json::json!({
            "fence": crate::units::business::i18n::api::fence_part_label(block.part),
            "line": crate::units::business::i18n::api::fence_blocked_line(block),
        }),
        notes: Vec::new(),
    })
}
