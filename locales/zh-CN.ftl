# 目的：回执说明的唯一文案源——每条消息的 id 是 kernel 码表的稳定码把 "." 换成 "-"（码表见 crates/kernel/src/kernel/contracts/note.rs）。
# 管：模型通道与界面共用的短句；占位符 { $name } 由结构化的 args 代入。
# 不管：子进程自己的原始输出（原样进 payload）、日志（只有码）。
# 约束：一行一条简单消息，不用 select / plural / 多行值——Web 侧用同一份文件做极简解析（不引 @fluent/bundle）；id 用连字符（Fluent 的 id 不认 "."）。
# 联动：src/units/business/i18n/domain.rs（Rust 渲染 + 目录导出）；新增码时同次补一条，测试按码表点名。

shell-exit = [shell] 退出码 { $code }
shell-signal = [shell] 退出码未知（被信号结束）
shell-timeout = [shell] 超时（{ $secs } 秒）：工具进程与它拉起的整棵进程树已被终止
shell-cancelled = [shell] 用户停止：工具进程与它拉起的整棵进程树已被终止
shell-place = [shell] cwd { $cwd } · 耗时 { $secs } 秒
shell-place-prep = [shell] 围栏准备 { $prep } 秒（已含在耗时里）
shell-shared-exec = [shell] 共享区不承载执行位：{ $script } 不能直接执行，用解释器跑（例如 bash { $script } 或 sh { $script }）
run-timeout = [超时] 工具进程与它拉起的整棵进程树已被终止
run-spawn-failed = 工具进程启动失败：{ $error }
fence-failed = [围栏] 工具进程没有进入围栏：命令未执行（当前能力等级见启动报告）
fence-refused = [围栏] 按本次执行的围栏要求拒绝执行：命令未执行
fence-degraded-fs = [围栏] 文件系统围栏这次没装上：按如实降级继续执行（可达范围没有强制）
fence-degraded-net = [围栏] 网络围栏这次没装上：按如实降级继续执行（出站没有强制）
fence-degraded-tree = [围栏] 进程树围栏这次没装上：工具退出后它拉起的子孙进程可能不被一并终止
fence-scope = [围栏] 这次是在围栏里跑的：可写 { $write }；只读根 { $read } 个；网络 { $net }。非零退出不代表越界被拒；若本次操作涉及范围外路径，可能被围栏拒绝
fence-unmet = [围栏] 这条会话要求 { $missing }，但本机机制不可用或未获授权；本次不执行（要无围栏运行，请在创建会话时选「无沙箱」）
fence-mech-unavailable = [围栏] 本机环境不允许装围栏：{ $reason }{ $detail }
fence-mech-broken = [围栏] 围栏机制装不上：{ $reason }{ $detail }
result-truncated = [结果截断] 输出共 { $total } 字符；保留开头 { $head } 与结尾 { $tail } 字符。
result-truncated-command = 需要更多请缩小命令的输出，或把结果写到文件后分段查看。
result-truncated-read = 需要更多请缩小单次读取范围，分段查看。
result-truncated-context = [上下文将满] 本次只按剩余空间保留 { $limit } 字符；继续前请先压缩会话，或分页读取。

# 分级标签：CLI 把一次调用归成三态时用它们（界面用图标与颜色，不用这些词）。
cli-ok = 成功
cli-warning = 警告
cli-error = 失败

# 枚举型参数的可读词：渲染时按 enum-<参数名>-<值> 取（见 i18n.rs 的 resolve_arg）；参数本身仍携带稳定 id。
# 这些不是码表条目（不在 codes::ALL），只是渲染期词表，故不进 messages 导出。
enum-net-off = 关
enum-net-public = 公网
enum-net-local = 仅回环
enum-missing-fs = 文件系统围栏
enum-missing-net = 网络围栏
enum-missing-tree = 进程树围栏
enum-missing-env = 环境白名单
enum-reason-win-profile = 容器 profile 建不起来
enum-reason-win-net = internetClient 能力建不起来
enum-reason-win-sid = 容器 profile 已建起却派生不出容器 SID
enum-reason-no-fs = 本平台没有接入文件系统围栏（只有超时与整棵树终止）
enum-reason-macos-abi = 本机 sandbox_init 不产生实际约束（该私有 ABI 在新版 macOS 上已失效）
enum-reason-linux-landlock = 本机 Landlock 不产生实际约束（内核不支持，或规则被内核拒绝）
enum-reason-linux-seccomp = 本机 seccomp 不产生实际约束（内核不支持或环境不允许）
enum-reason-linux-netns = 建不出非特权网络命名空间（Ubuntu 23.10+ 默认用 AppArmor 挡住未受约束进程：kernel.apparmor_restrict_unprivileged_userns=1）。要在这台机器上用端口级回环：给本产品的可执行文件装一份只授 userns 的 AppArmor profile（做法见 docs/permission/README.md），或由管理员执行 sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0；两者都没做时带 local_ports 的调用会被拒绝执行，不降级成回环全通
enum-reason-platform-no-relay = 本平台没有端口级回环中继（这是平台事实，不是本机设置问题）：这一侧不能只放行清单内的本机端口
enum-reason-selfcheck = 测试注入：按本机不允许处理
enum-reason-install = 机制安装失败
enum-status-ok = 成功
enum-status-fail = 失败

# 能力层业务句：转录行与发给模型的消息抬头（码表见 note.rs；模型通道按源语言渲染）。
tools-result = 工具 { $label } → { $status }
tools-result-header = [工具结果] { $label }
agent-envelope-repaired = [信封修复] { $what }；核心按无歧义的写法修好后执行了本次调用（下次请直接输出合法信封）。
transcript-cut = （已中断）
transcript-truncated = （本段被输出长度截断）

# 工具错误句与结果抬头（tools.* / grep.*）：码表见 note.rs；模型通道按源语言渲染。
tools-unknown-tool = 未知的内置工具：{ $name }
tools-bad-json = 参数不是合法 JSON：{ $error }

# VM 传输护栏（不是模型可见预算）：只挡撑爆通道的巨量输出。
vm-output-capped = [截断] 输出共 { $total } 字符，仅保留前 { $kept }
vm-output-capped-head-tail = [截断] 输出共 { $total } 字符；保留开头 { $head } 与结尾 { $tail } 字符

# 能力层业务回执：工具 / 检索 / 克隆 / shell / QGA / agentloop / 讨论。
tools-report-line = { $key }：{ $value }
shell-command-too-long = 命令太长（{ $count } 字符，上限 { $limit }）：这条命令没有执行；请缩短命令或拆分调用。
shell-ports-too-many = local_ports 最多 { $limit } 个端口（这次给了 { $given } 个）：一个中继进程绑这么多监听没有意义，请只列测试真正要连的端口。
shell-port-not-number = local_ports 的成员必须是端口号（整数 1-65535），这次给了 { $value }：这条调用没有执行。
shell-port-out-of-range = local_ports 里的 { $port } 不是合法端口（1-65535）：这条调用没有执行。
vm-guest-exited = QEMU 进程已退出（{ $status }）
vm-qga-channel = QGA 通道
vm-qga-read-timeout-failed = 给 QGA 通道设读超时失败：{ $error }
vm-qga-disconnected = QGA 通道断了
vm-qga-bad-json = QGA 回包不是 JSON：{ $error }
vm-qga-sync-failed = QGA 同步不上
vm-qga-no-file-handle = QGA 没给出文件句柄
vm-qga-fence-write-failed = 把 per-agent 围栏写进 guest 失败：{ $error }
vm-qga-no-pid = QGA 没给出进程号：{ $reply }
vm-qga-no-return = QGA 回包里没有 return
vm-qga-exec-timeout = 等 guest 里的命令超时
vm-qga-write-zero = QGA 写 guest 文件返回 0 字节
vm-qga-read-no-return = QGA 读文件回包里没有 return
agent-stopped-batch = 用户已停止：这一轮的工具调用**没有执行**。
agent-repeat-advice-shell = 先按回执里的错误类别（用法、语法、编码、围栏拒绝等）换做法；不要原样重试，也不需要为了“先取证”重复读同一文件。
agent-repeat-advice-generic = 先取证看清现状，再换一种做法重发，别原样重试。
agent-repeat-failure-note = （本回合 { $name } 已连续失败 { $streak } 次：{ $advice }）
agent-length-truncated-log = 模型输出被长度截断（finish_reason={ $finish }）：第 { $round } 轮，正文 { $chars } 字
agent-envelope-native-log = 信封通道收到原生 tool_calls（{ $count } 个，finish_reason={ $finish }）：不执行，落失败工具行
agent-envelope-native-refused = 这一回合走**信封通道**，但供应商返回了原生工具调用（name={ $name }，finish_reason={ $finish }）；核心没有执行。请把同样的调用写成信封重发：{ $example }。
agent-native-envelope-refused = 这条通道用**原生工具调用**：正文里的 JSON 信封不会被当成调用执行。需要工具时请直接发起工具调用（一次可以发起多个）。
agent-malformed-truncated-note = 注意：这次输出是**被供应商按输出长度截断的**（finish_reason=length），不是你 JSON 写坏了——请把内容分次写，或把这一步拆小。

# 枚举值词（resolve_arg 按 enum-<key>-<value> 查）。
enum-mode-literal = 按字面
enum-mode-regex = 正则
enum-fold-ignore = 、忽略大小写
enum-method-none = 无
enum-kind-dir = 目录
enum-kind-file = 文件/链接
enum-state-present = 现在还在
enum-state-absent = 现在不在了

# 围栏维护子命令输出与内核机制提示（回执码基化 A4/A5）。
fence-usage-revoke = 用法：solomni --fence-revoke <SID> <路径>（按 SID 撤一条授权，台账外残留也照撤）
fence-usage-watchdog = 用法：solomni { $flag } <核心 pid> <子进程 pid>（内部协议，用户不用）
fence-usage-restore = 用法：solomni --fence-restore 路径（要整体收尾用 --fence-clean）
fence-usage-profile-rm = 用法：solomni --fence-profile-rm <profile 名>
fence-mech-line = [围栏] { $line }
fence-mech-optional-note = [围栏] { $note }（可选落点，本次照常执行）
fence-mech-unauthorized = [围栏] 容器围栏未启用（用户没授权在本机写权限）：外部工具按无围栏执行（能力等级见启动报告）。要启用：在设置里打开「允许 Windows 写本机目录 ACL」，或在 data/.home/settings.yaml 写 sandbox.machine.windows.write_acl: true
fence-mech-unauthorized-service = [围栏] 容器围栏未启用（用户没授权在本机写权限）：常驻服务按无围栏执行（要启用：在设置里打开「允许 Windows 写本机目录 ACL」，或写 sandbox.machine.windows.write_acl: true）
fence-mech-service-blocked = [围栏] 服务起不来（必要落点授不上）：{ $detail }
fence-ledger-serialize-failed = [围栏] 台账序列化失败：{ $detail }
fence-ledger-snapshot = [快照] { $path }（记于 { $at } 秒；{ $state }）
fence-ledger-grant = [授权] { $sid } → { $path }（权限位 { $rights }，记于 { $at } 秒；{ $state }）
fence-ledger-profile = [profile] { $path }（记于 { $at } 秒；{ $state }）
fence-ledger-owner = pid { $pid }（创建于 { $start }）
fence-ledger-owner-lease = pid { $pid }（创建于 { $start }，会话 { $lease }）
fence-ledger-owners = ；归属：{ $who }
fence-ledger-ace-sids = ；盘上显式包授权：{ $sids }
fence-ledger-note = ；{ $note }
fence-ledger-empty = 台账里没有条目
fence-ledger-orphan-profiles = ；台账外还有 { $count } 个容器 profile（不自动回收，用 --fence-clean 处理）
fence-ledger-skipped-suffix = ；另有 { $count } 条无法判定已跳过
fence-ledger-reconcile-failed = 对账未完成：{ $errors }（已还原 { $restored } 处、撤销 { $reclaimed } 条、删 { $deleted } 个 profile；台账保留供重试{ $suffix }）{ $orphan }
fence-ledger-reconcile-note = { $note }{ $orphan }
fence-ledger-reconcile-unjudgeable = 没有可回收的陈旧授权；{ $count } 条无法判定已跳过（用 --fence-clean 处置）
fence-ledger-reconcile-nothing = 没有陈旧授权，无需回收
fence-ledger-skipped-paren = （另有 { $count } 条无法判定已跳过）
fence-ledger-reconcile-done = 已回收陈旧授权：还原快照 { $restored } 处、撤销授权 { $reclaimed } 条、删除 profile { $deleted } 个；保留 { $kept } 条{ $suffix }{ $orphan }
fence-ledger-save-failed = 授权台账落盘失败：{ $detail }
fence-ledger-read-sd-failed = 读原始安全描述符失败：{ $detail }
fence-ledger-update-failed-suffix = ；台账更新失败：{ $detail }
fence-ledger-lock-poisoned = 台账进程内锁已被毒化
fence-ledger-mkdir-failed = 建台账目录失败：{ $detail }
fence-ledger-backup-mkdir-failed = 建台账备份目录失败：{ $detail }
fence-ledger-backup-failed = 备份台账失败：{ $detail }
fence-ledger-backup-prune-failed = [围栏] 旧台账备份未清理（{ $name }）：{ $detail }
fence-ledger-unparsed-aces = 这个落点上有 { $count } 条布局认不出的 ACE
fence-ledger-lock-failed = 台账加锁失败：{ $detail }
fence-ledger-no-record = 没有台账：本程序没在本机写过权限项
fence-ledger-path-absent = 这个路径现在不在了
fence-ledger-ace-gone = 台账里记着这条授权，盘上已经没有这个 SID 的允许 ACE
fence-ledger-machine-scope = 机器级授权：授给本产品能力 SID、跨会话复用；启动对账不回收（要撤用 --fence-clean 或按条撤销）
fence-ledger-profile-absent = 这个 profile 现在不在了
fence-ledger-restore-no-snapshot = 台账里没有这个路径的快照：{ $path }
fence-ledger-path-gone = 这个路径现在不在了：{ $path }
fence-ledger-restore-failed = 还原未完成（{ $path }）：{ $detail }
fence-ledger-restored-update-failed = 已还原该条，但台账更新失败：{ $detail }
fence-ledger-restored = 已按台账还原这一条快照的原始权限：{ $path }
fence-ledger-revoke-failed = 撤销未完成（{ $sid }，{ $path }）：{ $detail }
fence-ledger-revoked-update-failed = 已撤掉该条 ACE，但台账更新失败：{ $detail }
fence-ledger-revoked = 已按台账撤销这一条授权：{ $sid } → { $path }
fence-ledger-revoked-orphan = 已撤销这一条 ACE（它**不在台账里**——台账外残留）：{ $sid } → { $path }
fence-ledger-revoke-ace-gone = 盘上已经没有这个 SID 的允许 ACE；台账里那一条已删：{ $sid } → { $path }
fence-ledger-revoke-nothing = 盘上本来就没有这个 SID 的允许 ACE，台账里也没有这一条：{ $sid } → { $path }
fence-ledger-profile-undeletable = 删不掉这个容器 profile：{ $name }
fence-ledger-profile-deleted-update-failed = 已删掉该 profile，但台账更新失败：{ $detail }
fence-ledger-profile-deleted = 已按台账删掉这个容器 profile：{ $name }
fence-ledger-profile-deleted-orphan = 已删掉这个容器 profile（它**不在台账里**）：{ $name }
fence-ledger-profile-gone = 这个 profile 已经不在了；台账里那一条已删：{ $name }
fence-ledger-profile-nothing = 这个 profile 本来就不在，台账里也没有这一条：{ $name }
fence-ledger-clean-failed = 台账回收未完成：{ $errors }（已还原 { $restored } 处、已撤销 { $removed } 条、已删 { $deleted } 个 profile；台账保留供重试）
fence-ledger-clean-drop-failed = 权限项已清干净，但删除授权台账失败：{ $detail }
fence-ledger-update-failed = 授权台账更新失败：{ $detail }
fence-ledger-cleaned-all = 已还原 { $restored } 处原始权限、撤销 { $removed } 条授权、删除 { $deleted } 个容器 profile
fence-ledger-cleaned = 已还原 { $restored } 处原始权限、撤销 { $removed } 条按次 / 会话授权、删除 { $deleted } 个容器 profile；保留 { $kept } 条机器级授权（用 --fence-clean 全量回收）
fence-ledger-lease-required = 按会话释放需要一个租约（空租约不留归属）
fence-ledger-profile-delete-failed = 删除容器 profile 失败：{ $name }
fence-ledger-list-profiles-failed = 列举容器 profile 失败：{ $detail }
fence-ledger-backup-failed-continue = 台账备份失败（继续回收）：{ $detail }
fence-ledger-reconcile-profile-failed = 删不掉容器 profile：{ $name }
fence-ledger-record-update-failed = 台账更新失败：{ $detail }
fence-ledger-profile-lock-failed = [围栏] 容器 profile 台账加锁失败（影响收尾的精确回收）：{ $detail }
fence-ledger-profile-save-failed = [围栏] 容器 profile 台账落盘失败（影响收尾的精确回收）：{ $detail }
fence-ledger-no-localappdata = 取不到 LOCALAPPDATA（容器 profile 的存储根）
fence-ledger-orphan-scan-skip = [围栏] { $detail }：该容器的孤儿扫描跳过
fence-ledger-orphan-revoke-failed = 孤儿撤权未完成（{ $path }）：{ $detail }
fence-ledger-orphan-revoke-sid-failed = 孤儿撤权未完成（{ $path }，{ $sid }）：{ $detail }
fence-ledger-call-dir-delete-failed = 删按次临时目录失败（{ $path }）：{ $detail }
fence-ledger-other-no-reconcile = 本平台的围栏不留权限项，没有台账可对账
fence-ledger-other-no-record = 本平台的围栏不留权限项，没有台账
fence-ledger-other-no-restore = 本平台的围栏不留权限项，没有可还原的快照
fence-ledger-other-no-revoke = 本平台的围栏不留权限项，没有可撤销的授权
fence-ledger-other-no-profile = 本平台没有容器 profile
fence-ledger-other-no-clean = 本平台的围栏不留权限项，无需清理
fence-clean-reclaim-failed = 台账回收未完成：{ $detail }
fence-clean-no-orphan-aces = 产品根内没有台账外的孤儿授权
fence-clean-orphan-aces = 产品根内孤儿授权清扫：连树撤掉 { $count } 处
fence-clean-orphan-aces-failed = 孤儿授权清扫未完成：{ $detail }
fence-clean-profiles = 扫掉 { $count } 个本程序建过的容器 profile
fence-clean-profiles-failed = 容器 profile 清扫未完成：{ $detail }
fence-clean-no-view-drives = 没有残留的视图盘盘符映射
fence-clean-view-drives = 撤掉 { $count } 个残留的视图盘盘符映射
fence-clean-failed-line = [围栏] 清理未完成：{ $line }
fence-clean-done-line = [围栏] 清理完成：{ $line }
fence-gate-mutex-failed = 建不出授权互斥体（{ $name }）：{ $detail }
fence-gate-wait-timeout = 等另一处授权让出超时（{ $name }，等待结果 { $wait }）：同一落点上的写一直没结束
shell-ps-locate-failed = [shell] 当前定位没能切到工作目录（{ $p0 }）：{ $p1 }
shell-no-sandbox = shell 没有可写的私有沙箱（cwd 为空）
shell-write-script-failed = 写 shell 临时脚本失败：{ $detail }
shell-create-script-failed = 建 shell 临时脚本失败：{ $detail }
shell-create-script-exhausted = 建 shell 临时脚本失败：名字用完了
