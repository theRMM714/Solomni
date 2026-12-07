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
fence-mech-unavailable = [围栏] 本机环境不允许装围栏：{ $reason }{ $detail }
fence-mech-broken = [围栏] 围栏机制装不上：{ $reason }{ $detail }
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
enum-reason-win-profile = 容器 profile 建不起来
enum-reason-win-net = internetClient 能力建不起来
enum-reason-win-sid = 容器 profile 已建起却派生不出容器 SID
enum-reason-no-fs = 本平台没有接入文件系统围栏（只有超时与整棵树终止）
enum-reason-macos-abi = 本机 sandbox_init 不产生实际约束（该私有 ABI 在新版 macOS 上已失效）
enum-reason-linux-landlock = 本机 Landlock 不产生实际约束（内核不支持，或规则被内核拒绝）
enum-reason-linux-seccomp = 本机 seccomp 不产生实际约束（内核不支持或环境不允许）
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
collab-envelope-missing = 　（信封缺失，按发言收录）

# 工具错误句与结果抬头（tools.* / grep.*）：码表见 note.rs；模型通道按源语言渲染。
tools-unknown-tool = 未知的内置工具：{ $name }
tools-bad-json = 参数不是合法 JSON：{ $error }
tools-missing-path = 缺少必填参数 path
tools-root-not-found = 找不到落点对应的根：{ $spec }
tools-list-header = [list] { $spec } （{ $count } 项）
tools-missing-paths = 缺少必填参数 paths（要删除的路径数组）
tools-paths-empty = paths 不能为空
tools-paths-not-string = paths 里每一项都必须是路径字符串
tools-delete-refused = delete 拒绝 { $spec }：{ $why }
tools-delete-shared-redirect = 共享区不在这里删：用 work_commit 的 deletes 显式列出
tools-delete-module = 模块目录（含 userdata）由模块自己的工具 / 服务进程维护；delete 只删你自己的沙箱
tools-delete-dir = { $spec } 是目录；要整棵删除，加 recursive=true
tools-read-header = [read] { $spec } （{ $bytes } 字节）
tools-read-past-end = （超出末行：该文件共 { $total } 行，offset 从 1 数起）
tools-read-line-capped = ［本行超过本次预算，已截断］
tools-read-range = 只读了第 { $from }-{ $to } 行（共 { $total } 行）
tools-read-at-end = （已到文件末尾，共 { $total } 行）
tools-edit-ws-diff = （第 { $line } 行与它只差空白：{ $actual }）
tools-read-failed-exists = 读取 { $spec } 失败，且它确实存在：{ $error }；这次没有写盘。
tools-read-failed-unknown = 读取 { $spec } 失败，也无法确认它是否存在：{ $error }；{ $fallback }
tools-rel-not-found = 找不到 { $spec } 在工作树里的相对路径
tools-edit-summary = - 更新 { $spec }（替换 { $count } 处）
tools-shared-read-denied = 读取被拒：当前会话没有共享区读取权限
tools-shared-walk-failed = 遍历共享区失败：{ $error }
tools-clone-bad-label = label 必须是单层目录名（不能含路径分隔 /）
tools-clone-label-invalid = label 非法：{ $error }
tools-clone-unknown-action = 未知的 work_clone 动作：{ $other }
tools-clone-absent = clone 副本 { $dir }/{ $label } 不存在，无需清理
tools-clone-cleaned = 已清理 clone 副本 { $dir }/{ $label }（永久删除，不可找回）
tools-cleanup-failed = 清理 { $dir }/{ $label } 失败：{ $error }
tools-clone-old-cleanup-failed = 清理旧副本 { $dir }/{ $label } 失败：{ $error }
tools-cloned = 已克隆到沙箱 { $dir }/{ $label }：{ $copied } 个文件，{ $bytes } 字节，方式 { $method }
tools-clone-skipped = ；跳过 { $skipped } 个无读权限的文件
tools-clone-missing-paths = ；未命中的 paths：{ $missing }
grep-glob-invalid = glob 不合法（{ $glob }）：{ $error }
grep-glob-invalid-simple = glob 不合法：{ $error }
grep-scan-failed = 扫描 { $display } 失败：{ $error }
grep-file-header = { $display }（{ $hits } 行）

# VM 传输护栏（不是模型可见预算）：只挡撑爆通道的巨量输出。
vm-output-capped = [截断] 输出共 { $total } 字符，仅保留前 { $kept }
vm-output-capped-head-tail = [截断] 输出共 { $total } 字符；保留开头 { $head } 与结尾 { $tail } 字符
