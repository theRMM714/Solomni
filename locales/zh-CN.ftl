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

# 能力层业务回执：工具 / 检索 / 克隆 / shell / QGA / agentloop / 讨论。
tools-list-empty = （空目录）
tools-list-row = { $name }{ $suffix }  { $bytes } 字节
tools-deleted-header = 已删除：
tools-delete-row = - { $spec }（{ $kind }）
tools-delete-interrupted = 删除中断：{ $spec } 失败：{ $error }；它前面的已删，后面的未动
tools-read-is-dir = 这是目录，不是文件：用 list 列它的内容（{ $spec }）。
tools-read-nothing = 什么都没读到（offset 越过了末行）
tools-read-line-cut = ［本行超过 { $limit } 字符，已截断］
tools-read-why-lossy = 文件含非法 UTF-8 字节，读到的不是全部原文
tools-read-why-line-cut = 有单行超过显示上限被截断，读到的不是全部原文
tools-read-why-window = 只读了第 { $from }-{ $to } 行（共 { $total } 行；本次到单次读取上限）
tools-read-more-window = （已显示第 { $from }-{ $to } 行，共 { $total } 行；本次到单次读取上限，继续读用 offset={ $offset }）
tools-read-more = （已显示第 { $from }-{ $to } 行，共 { $total } 行；继续读用 offset={ $offset }）
tools-read-lossy-note = [编码] 该文件含非法 UTF-8 字节，以上是按替换字符呈现的近似内容；本程序不猜编码。
tools-write-unreadable = { $spec } 现在读不到，无法判断是不是要覆盖已有内容；这次没有写盘。
tools-write-rel-not-found = 找不到 { $spec } 在工作树里的相对路径；这次没有写盘。
tools-write-done = [write] 已写入 { $spec }（{ $chars } 字符，UTF-8）
tools-edit-same-strings = old_string 与 new_string 相同：这次调用什么都不会变，核心没有写盘。
tools-edit-cut-refused = { $spec } 超过单次读取上限，核心只读到开头部分：照这个视图改写会丢掉没读到的内容，所以这次没有写盘。
tools-edit-lossy-refused = { $spec } 含非法 UTF-8 字节，本程序不猜编码：改写会把整份文件重写成 UTF-8，所以这次没有写盘。
tools-edit-not-found = 没找到 old_string（按**字面**匹配，含缩进与换行）。该文件共 { $total } 行；请先用 read 分段看清原文，或改用 write 整份重写。
tools-edit-many-hits = old_string 命中 { $count } 处（第 { $lines } 行）：补足上下文让它唯一，或加 "replace_all":true 全改。
tools-edit-done = [edit] 已改 { $spec }（替换 { $count } 处；该文件现 { $total } 行）
tools-patch-empty = 补丁正文是空的：这次调用没有带任何 *** Add File / *** Update File 块。正文要整段写进 body 参数（信封通道写在信封之后），核心没有执行任何写入。
tools-patch-overwrite-row = - 整份覆盖 { $spec }（{ $chars } 字符）
tools-patch-add-row = - 新建 { $spec }（{ $chars } 字符）
tools-patch-update-missing = { $spec } 不存在：Update 只能改已有文件，新建请用 *** Add File:
tools-patch-edit-failed = [patch] 第 { $block } 块的第 { $edit } 处改动不成立，**没有任何文件被写入**：{ $why }（{ $spec }）
tools-patch-transact-failed = [patch] 写盘事务失败，**没有任何文件被写入**（已回滚）：{ $error }
tools-patch-done-header = [patch] 已应用 { $blocks } 块改动，写了 { $files } 个文件：
tools-report-line = { $key }：{ $value }
tools-clone-low-disk = 磁盘余量不足：克隆约需 { $estimate } 字节，当前剩余 { $free } / 共 { $total }；克隆后须至少保留 { $percent }% 余量。请用 paths 收窄范围。
tools-clone-copy-interrupted = 复制中断：{ $rel } 失败：{ $error }；它前面的已拷，后面的未动
tools-clone-test-entry = 测试入口：cd { $dir }/{ $label }（shell 在私有沙箱内跑，共享区零改动）
tools-clone-paths-not-array = paths 必须是路径字符串数组
grep-pattern-invalid = pattern 不是合法正则：{ $error }。要按字面匹配就加 "fixed":true。
grep-missing-pattern = 缺少必填参数 pattern（要搜的文本；想按字面匹配加 "fixed":true）
grep-mode = { $mode }{ $fold }
grep-glob-note = ，glob { $globs }
grep-header = [grep] { $spec } 匹配「{ $pattern }」（{ $mode }{ $glob }）
grep-no-hits = （没有命中行）
grep-stats = 命中 { $hits } 行 / { $files } 个文件；扫描 { $scanned } 个文件（跳过 { $binary } 个二进制、{ $denied } 个无读权限）
grep-ignore-note = （被 .gitignore / .workignore 排除的文件不会出现在结果里；要连它们一起搜加 "no_ignore":true，隐藏文件加 "hidden":true）
grep-cut-files = [截断] 目录里有 { $walked } 个文件，只扫了前 { $limit } 个；用 glob 或更小的 path 缩小范围。
grep-cut-per-file = [截断] 有文件命中超过 { $limit } 行，多出的只计数没列出；单独搜那个文件或缩小 pattern。
grep-cut-max = [截断] 已达到 max={ $max } 条上限，后面的文件没有扫。
grep-cut-budget = [截断] 回执超过本次预算，只列出了前一部分。
grep-long-lines = [长行] { $count } 行超过 64 KiB，超出部分没有参与匹配。
grep-lossy-note = [编码] 有文件含非法 UTF-8 字节，命中行按替换字符呈现。
grep-no-ignore-note = [过滤] 这次关掉了忽略规则与工作区过滤，.git 与 node_modules 之类也会被扫。
shell-command-too-long = 命令太长（{ $count } 字符，上限 { $limit }）：请先用 write 把脚本写进你的沙箱，再执行那个脚本（这条命令没有执行）。
shell-ports-too-many = local_ports 最多 { $limit } 个端口（这次给了 { $given } 个）：一个中继进程绑这么多监听没有意义，请只列测试真正要连的端口。
shell-port-not-number = local_ports 的成员必须是端口号（整数 1-65535），这次给了 { $value }：这条调用没有执行。
shell-port-out-of-range = local_ports 里的 { $port } 不是合法端口（1-65535）：这条调用没有执行。
vm-qemu-exited = QEMU 进程已退出（{ $status }）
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
agent-core-op-unknown-tool = 核心操作的入口工具不在清单里：{ $tool }（见 core_op::CORE_OP_TOOLS）
agent-stopped = 已停止
agent-core-op-bad-json = { $tool } 的参数不是合法 JSON（{ $error }）：{ $args }
agent-core-op-no-call = 没有调用 { $tool }（核心操作必须走工具调用）：{ $raw }
agent-stopped-batch = 用户已停止：这一轮的工具调用**没有执行**。
agent-repeat-advice-patch = 先 read 目标文件，把要改的行连同缩进**整行照抄**进 SEARCH（别凭记忆写），再发一次。
agent-repeat-advice-generic = 先取证（read / list / grep）看清现状，再换一种做法重发，别原样重试。
agent-repeat-failure-note = （本回合 { $name } 已连续失败 { $streak } 次：{ $advice }）
agent-length-truncated-log = 模型输出被长度截断（finish_reason={ $finish }）：第 { $round } 轮，正文 { $chars } 字
agent-envelope-native-log = 信封通道收到原生 tool_calls（{ $count } 个，finish_reason={ $finish }）：不执行，落失败工具行
agent-envelope-native-refused = 这一回合走**信封通道**，但供应商返回了原生工具调用（name={ $name }，finish_reason={ $finish }）；核心没有执行。请把同样的调用写成信封重发：{ $example }。
agent-native-envelope-refused = 这条通道用**原生工具调用**：正文里的 JSON 信封不会被当成调用执行。需要工具时请直接发起工具调用（一次可以发起多个）。
agent-malformed-truncated-note = 注意：这次输出是**被供应商按输出长度截断的**（finish_reason=length），不是你 JSON 写坏了——请把内容分次写，或把这一步拆小。
collab-member-unanswered = [{ $id }] 本轮未回应

# 枚举值词（resolve_arg 按 enum-<key>-<value> 查）。
enum-mode-literal = 按字面
enum-mode-regex = 正则
enum-fold-ignore = 、忽略大小写
enum-method-none = 无
enum-kind-dir = 目录
enum-kind-file = 文件/链接
