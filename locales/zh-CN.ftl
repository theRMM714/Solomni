# 目的：回执说明的唯一文案源——每条消息的 id 是 kernel 码表的稳定码把 "." 换成 "-"（码表见 src/kernel/contracts/note.rs）。
# 管：模型通道与界面共用的短句；占位符 { $name } 由结构化的 args 代入。
# 不管：子进程自己的原始输出（原样进 payload）、日志（只有码）。
# 约束：一行一条简单消息，不用 select / plural / 多行值——Web 侧用同一份文件做极简解析（不引 @fluent/bundle）；id 用连字符（Fluent 的 id 不认 "."）。
# 联动：src/kernel/detail/i18n.rs（Rust 渲染 + 目录导出）；新增码时同次补一条，测试按码表点名。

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
result-truncated = [结果截断] 输出共 { $total } 字符；保留开头 { $head } 与结尾 { $tail } 字符。
result-truncated-command = 需要更多请缩小命令的输出（只取要看的行、或用 head/tail 之类的筛选），或把输出写到文件再用 read 分段查看。
result-truncated-read = 需要更多请用 offset/limit 分段读取。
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
enum-status-ok = 成功
enum-status-fail = 失败

# 能力层业务句：转录行与发给模型的消息抬头（码表见 note.rs；模型通道按源语言渲染）。
tools-result = 工具 { $label } → { $status }
tools-result-header = [工具结果] { $label }
agent-envelope-repaired = [信封修复] { $what }；核心按无歧义的写法修好后执行了本次调用（下次请直接输出合法信封）。
transcript-cut = （已中断）
transcript-truncated = （本段被输出长度截断）
collab-envelope-missing = 　（信封缺失，按发言收录）
