//! 目的：围栏的**意图**——谁（不透明标签 + 租约）要在哪些路径上得到什么访问、网络要不要；平台无关的纯数据。
//! 管：`FencePlan` / `Grant` / `Access` / `Reach` / `NetPolicy`、执行宽严 `FenceRunPolicy`、
//!   落点授不上的中性事实 `FenceBlocked`、守门进程的失败退出码 `FENCE_FAILED`。
//! 不管：意图怎么从沙箱与模块事实派生（`units/business/tools/domain/fence.rs`）；
//!   意图怎么落到本机机制（`detail/confine` 的平台实现）；按次租约与按次围栏要求（`kernel/domain/fence.rs`）。
//! 联动：由 `crates/kernel/src/kernel/api/fence.rs` 重导出；守门进程协议与工具执行层消费它。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 目的：围栏装不上时守门进程的退出码——工具执行据此如实报错，不静默。
/// 约束：这是**守门进程协议的**退出码（守门进程返它，调用方按它判失败），改它等于改协议。
pub const FENCE_FAILED: i32 = 111;

/// 目的：Linux 围栏的只读运行基线——解释器、运行库与系统配置所在处；本机后端与 guest 助手共用这一份。
/// 约束：guest 里也必须能读到 DNS 与 CA 配置，否则联网档的域名解析与 TLS 校验会失败；
///   路径不存在时由各消费者跳过，不在这里按发行版裁剪。
pub const LINUX_READ_ONLY_BASELINE: &[&str] = &[
    "/usr",
    "/bin",
    "/sbin",
    "/lib",
    "/lib64",
    "/lib32",
    "/etc/ld.so.cache",
    "/etc/localtime",
    "/etc/terminfo",
    // DNS：glibc 解析域名要读这三个文件；不放行时 getaddrinfo 直接失败（EAI_NONAME）。
    // /etc/resolv.conf 常是指向 /run 下运行时文件的符号链接，目标也要可达。
    "/etc/resolv.conf",
    "/etc/hosts",
    "/etc/nsswitch.conf",
    "/run/systemd/resolve",
    "/run/resolvconf",
    // TLS：Node 初始化 OpenSSL 读配置；curl / Python 校验服务端证书读 CA 目录。
    "/etc/ssl/openssl.cnf",
    "/etc/pki/tls/openssl.cnf",
    // Debian / Ubuntu 的 CA 目录；其中条目可能指向 /usr/share/ca-certificates（/usr 已放行）。
    "/etc/ssl/certs",
    // RHEL / Fedora 的 CA 目录与实际的信任库（ca-bundle.crt 常是指向这里的符号链接）。
    "/etc/pki/tls/certs",
    "/etc/pki/ca-trust",
    "/dev/null",
    "/dev/zero",
    "/dev/urandom",
    "/dev/random",
    "/proc/self",
    "/proc/meminfo",
    "/sys/devices/system/cpu",
];

/// 目的：Linux 运行时基线里**要可写**的设备文件——标准重定向要能丢弃输出。
/// 约束：只给这些设备文件本身，不给整个 /dev；其余基线路径仍只读。
pub const LINUX_WRITABLE_BASELINE: &[&str] = &["/dev/null"];

/// 目的：这一趟执行对围栏机制的要求——机制装不上时是降级还是拒绝。
/// 约束：由本次会话的 `AccessPlan` 编译而来；`allow_degraded` 不落盘，只随请求走。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FenceRunPolicy {
    #[serde(default)]
    pub require_fs: bool,
    #[serde(default)]
    pub require_net: bool,
    #[serde(default)]
    pub require_tree: bool,
    #[serde(default)]
    pub require_env: bool,
    #[serde(default = "default_allow_degraded")]
    pub allow_degraded: bool,
    /// 目的：这一趟**不做任何 OS 围栏**（会话选了「无沙箱」）：机制侧不装围栏，也不要求它。
    /// 约束：只对显式选择生效；它不改变任何路径授予或网络意图，只让机制如实放行。
    #[serde(default)]
    pub unfenced: bool,
}

fn default_allow_degraded() -> bool {
    true
}

impl Default for FenceRunPolicy {
    fn default() -> Self {
        FenceRunPolicy {
            require_fs: false,
            require_net: false,
            require_tree: false,
            require_env: false,
            allow_degraded: true,
            unfenced: false,
        }
    }
}

/// 目的：一份授予的**访问档**——只有两档：执行位随读写一起给。
/// 约束：三平台都不支持单独收窄执行权（Windows 的 `RIGHTS_RW` / `RIGHTS_RO` 都含 `FILE_GENERIC_EXECUTE`，
///   Linux 的 `RW_ALL` / `RO_ALL` 都并进 `FS_EXECUTE`，macOS 由 `(allow process*)` 全局放行），
///   所以不设 `Exec` 档——设了也落实不了，只会变成一句假话。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Access {
    /// 只读：能读、能列目录、能执行其中已有的文件。
    Read,
    /// 读写：读之上再能写、删、改权限。
    Write,
}

/// 目的：一份授予的**落点形状**。
/// 约束：`Dir` 是"只这一层、不含子孙"；Landlock（path-beneath）与 seatbelt（subpath）只有子树粒度，
///   在那里按 `Tree` 落实——如实放宽，不假装收窄。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Reach {
    /// 只有这一层。
    Dir,
    /// 整棵子树。
    Tree,
}

/// 目的：这条授予**算谁的**——决定授权落在谁的账上、跟谁一起回收。
/// 约束：`Call` 是默认，一次执行一次写、随这次执行回收；`Workspace` 只出现在工作区共享区的只读授予上：
///   共享根由多个执行共用，所以 ACE 授给共享级能力身份、机器级归属，
///   不随任何一次执行或任何一个会话写第二遍、也不随它们回收。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GrantOwner {
    /// 这一次执行（私有沙箱、模块目录、数据边界这些按调用派生的落点）。
    #[default]
    Call,
    /// 同一共享根的多次执行复用这一份授权（归属由调用方决定）。
    Shared,
}

/// 目的：一条"某个路径上给到什么访问、给到多深"的意图；平台按自己的机制落实它。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub path: PathBuf,
    pub access: Access,
    pub reach: Reach,
    /// 目的：这条授予属于哪个数据区（调用方声明的不透明标识；内核不猜路径）。
    #[serde(default)]
    pub data_scope: Option<String>,
    /// 目的：这条是**可信执行基座**（工具链 / 运行包 / 模块代码）：只读二进制、不带 scope，机器级一次授权即可。
    #[serde(default)]
    pub trusted: bool,
    /// 目的：这条授予算谁的（默认这一次执行）。
    #[serde(default)]
    pub owner: GrantOwner,
}

impl Grant {
    /// 目的：只这一层可读（如工具链安装根：不递归）。
    pub fn read(path: impl Into<PathBuf>) -> Grant {
        Grant {
            path: path.into(),
            access: Access::Read,
            reach: Reach::Dir,
            owner: GrantOwner::Call,
            data_scope: None,
            trusted: false,
        }
    }

    /// 目的：整棵子树可读（模块目录：工具脚本与依赖都在里面，必须递归可读）。
    pub fn read_tree(path: impl Into<PathBuf>) -> Grant {
        Grant {
            path: path.into(),
            access: Access::Read,
            reach: Reach::Tree,
            owner: GrantOwner::Call,
            data_scope: None,
            trusted: false,
        }
    }

    /// 目的：整棵子树可读，且这份授予算**工作区的**（共享区：同一工作区的所有会话共用一份）。
    /// 约束：只用在工作区共享区上——它是跨会话复用的落点，ACE 必须授给工作区级能力身份，
    ///   不能授给某一次执行的容器 SID（那会随会话建删重复写、重复回收）。
    pub fn shared_read_tree(path: impl Into<PathBuf>) -> Grant {
        Grant {
            path: path.into(),
            access: Access::Read,
            reach: Reach::Tree,
            owner: GrantOwner::Shared,
            data_scope: None,
            trusted: false,
        }
    }

    /// 目的：只这一层可读，且属于可信执行基座（工具链 bin 这类）。
    pub fn trusted_read(path: impl Into<PathBuf>) -> Grant {
        Grant {
            path: path.into(),
            access: Access::Read,
            reach: Reach::Dir,
            owner: GrantOwner::Call,
            data_scope: None,
            trusted: true,
        }
    }

    /// 目的：整棵子树只读，且属于可信执行基座（机器级授权，不按会话重复写）。
    pub fn trusted_read_tree(path: impl Into<PathBuf>) -> Grant {
        Grant {
            path: path.into(),
            access: Access::Read,
            reach: Reach::Tree,
            owner: GrantOwner::Call,
            data_scope: None,
            trusted: true,
        }
    }

    /// 目的：给这条授予标上「属于某个模块的数据区」（容器令牌按它带模块数据能力）。
    pub fn with_data_scope(mut self, scope: impl Into<String>) -> Grant {
        self.data_scope = Some(scope.into());
        self
    }

    /// 目的：整棵子树可读写（私有沙箱、模块自己的 `userdata/`）。
    pub fn write_tree(path: impl Into<PathBuf>) -> Grant {
        Grant {
            path: path.into(),
            access: Access::Write,
            reach: Reach::Tree,
            owner: GrantOwner::Call,
            data_scope: None,
            trusted: false,
        }
    }
}
/// 目的：出站网络的意图（由会话的 `AccessPlan` 编译而来）。
/// 约束：Windows 只放行公网出站，不授 private network / loopback；要连宿主回环只能显式要 `Local`（由中继落实）；
///   Linux 的 `Off` 用 seccomp 拒绝非本地 socket（`Public` 不装网络过滤器）；macOS 放行 `network-outbound`。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NetPolicy {
    /// 断网。
    #[default]
    Off,
    /// 放行公网出站。
    Public,
    /// **只**放行这些宿主回环端口的出站（容器里表现为 `127.0.0.2:<端口>` 可连，其余照旧不可达）。
    /// 约束：Windows 与 Linux 有落实（容器内中继 + 宿主侧按端口校验）；Linux 落不落得成还看本机建不建得出
    ///   网络命名空间（`Confine::local_relay`），建不出的平台**拒绝执行**、不降级成回环全通。
    Local {
        /// 要放行的宿主回环端口（容器侧绑同名端口，只在这份清单里的端口会被宿主真正 dial）。
        ports: Vec<u16>,
    },
}

impl From<bool> for NetPolicy {
    fn from(on: bool) -> NetPolicy {
        NetPolicy::from_flag(on)
    }
}

impl NetPolicy {
    /// 目的：把布尔开关翻成策略（派生点手里通常只是一个 `bool`）。
    pub fn from_flag(on: bool) -> NetPolicy {
        if on {
            NetPolicy::Public
        } else {
            NetPolicy::Off
        }
    }

    /// 目的：要不要放行**公网**出站（`Local` 不算：它只碰宿主回环，不碰公网）。
    pub fn on(&self) -> bool {
        matches!(self, NetPolicy::Public)
    }

    /// 目的：这次要放的宿主回环端口；`None` = 不是 `Local` 档。
    /// 约束：Windows 与 Linux 的容器中继逐端口消费它（其余平台的后端只按 `is_local` 判中继能力），
    ///   没有中继的构建里它是没有调用点的访问器——`allow` 只豁免这一条，并带着这条理由。
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    pub fn local_ports(&self) -> Option<&[u16]> {
        match self {
            NetPolicy::Local { ports } => Some(ports),
            _ => None,
        }
    }

    /// 目的：是不是 `Local` 档（容器侧要起中继）。
    pub fn is_local(&self) -> bool {
        matches!(self, NetPolicy::Local { .. })
    }
}

/// 目的：把三组路径摊成授予清单——写子树、单层只读、只读子树。
/// 约束：这是"三组路径"这一常见输入形状的便捷口（派生点与测试夹具用），不是对外的意图模型：
///   需要逐条表达时直接用 `Grant::read` / `read_tree` / `write_tree` 推 `grants`。
pub fn grants_of(
    write: Vec<PathBuf>,
    read_dir: Vec<PathBuf>,
    read_tree: Vec<PathBuf>,
) -> Vec<Grant> {
    let mut out: Vec<Grant> = Vec::with_capacity(write.len() + read_dir.len() + read_tree.len());
    out.extend(write.into_iter().map(Grant::write_tree));
    out.extend(read_dir.into_iter().map(Grant::read));
    out.extend(read_tree.into_iter().map(Grant::read_tree));
    out
}

/// 目的：一次外部进程执行的**围栏意图**（纯数据）：谁、在哪个目录、拿哪些路径的什么访问、网络要不要。
/// 约束：`home` 隐含一份"整棵子树可读写"的授予，不必重复写进 `grants`；
///   其余授予互不推导（不收窄、不合并），由平台各自如实落实。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FencePlan {
    /// 目的：调用方给的不透明标签（日志与容器身份派生用；内核不解释它是什么）。
    pub tag: String,
    /// 目的：本席所属会话的租约（会话 id；空 = 无会话，如独立模块工具）。
    ///   同一标签的多个并发会话共用同一容器 SID 与同一批授权，释放时靠它区分"还有哪个会话在用"。
    #[serde(default)]
    pub lease: String,
    /// 目的：该标签的私有沙箱——工具进程 HOME / TEMP 的落点（空 = 退回 cwd），隐含可读写。
    #[serde(default)]
    pub home: PathBuf,
    /// 目的：工具进程的工作目录（它所属模块的根目录）。
    pub cwd: PathBuf,
    /// 目的：除 `home` 之外的授予清单。
    #[serde(default)]
    pub grants: Vec<Grant>,
    /// 目的：这次执行要不要放行出站网络。
    pub net: NetPolicy,
}

impl FencePlan {
    /// 目的：把这个围栏的工作目录设成某个模块的根（该模块的工具就在这里跑）。
    /// 约束：只改工作目录，不改授予——cwd 可读由覆盖它的那条授予保证（模块目录恒在只读子树里）。
    pub fn at(&self, module_root: &Path) -> FencePlan {
        let mut out = self.clone();
        out.cwd = module_root.to_path_buf();
        out
    }

    /// 目的：该标签的私有沙箱（没有就退回工作目录）——环境里的 HOME / TEMP 落点。
    pub fn home_or_cwd(&self) -> PathBuf {
        if self.home.as_os_str().is_empty() {
            self.cwd.clone()
        } else {
            self.home.clone()
        }
    }

    /// 目的：某一档访问 + 某种落点形状下的全部路径（按清单序）——平台落实与测试断言都按它取。
    pub fn paths(&self, access: Access, reach: Reach) -> Vec<PathBuf> {
        self.grants
            .iter()
            .filter(|g| g.access == access && g.reach == reach)
            .map(|g| g.path.clone())
            .collect()
    }

    /// 目的：这次执行**可写**的根（`home` + 所有写授予）——撤销授权、容器身份指纹与挂载都按它算。
    pub fn write_roots(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        if !self.home.as_os_str().is_empty() {
            out.push(self.home.clone());
        }
        out.extend(
            self.grants
                .iter()
                .filter(|g| g.access == Access::Write)
                .map(|g| g.path.clone()),
        );
        out.sort();
        out.dedup();
        out
    }

    /// 目的：把若干根并进"整棵子树只读"的授予（运行包 / 工具链根这类派生根），随后收一遍重复与覆盖。
    pub fn extend_read_tree(&mut self, roots: impl IntoIterator<Item = PathBuf>) {
        self.grants.extend(roots.into_iter().map(Grant::read_tree));
        self.normalize();
    }

    /// 目的：收掉被写授予覆盖的读授予与完全重复的授予，并让清单顺序与平台无关地确定下来。
    /// 约束：写授予排在读授予之前（同一路径上先给宽的那一条）；被 `home` 或某条写子树覆盖的读授予直接去掉。
    pub fn normalize(&mut self) {
        let home = self.home.clone();
        let writes: Vec<PathBuf> = self
            .grants
            .iter()
            .filter(|g| g.access == Access::Write && g.reach == Reach::Tree)
            .map(|g| g.path.clone())
            .collect();
        let under = |path: &Path, root: &Path| {
            !root.as_os_str().is_empty() && (path == root || path.starts_with(root))
        };
        let mut kept: Vec<Grant> = Vec::with_capacity(self.grants.len());
        for grant in self.grants.drain(..) {
            if grant.access == Access::Read
                && (under(&grant.path, &home) || writes.iter().any(|w| under(&grant.path, w)))
            {
                continue;
            }
            kept.push(grant);
        }
        kept.sort_by(|a, b| {
            let wide = |g: &Grant| matches!(g.access, Access::Write);
            wide(b)
                .cmp(&wide(a))
                .then_with(|| a.path.cmp(&b.path))
                .then_with(|| a.reach.cmp(&b.reach))
        });
        kept.dedup();
        self.grants = kept;
    }
}

/// 目的：一次围栏执行的**落点环节**——授权装不上的时候，用户与模型都要知道缺的是哪一环。
/// 约束：必要 / 可选的判据只在这里（`necessary`）；环节的**文案与补法**在用户态的 i18n 单元，内核只给枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FencePart {
    /// 解释器安装目录（基线只读，授给本产品能力 SID）。
    Interpreter,
    /// 数据区（只读子树）：工具脚本与它的依赖都在这里。
    DataScope,
    /// 私有家目录：工具进程 `HOME` / `TEMP` 的落点。
    PrivateHome,
    /// 其余**数据边界**：这次执行要用到的读写根。
    DataBoundary,
    /// 计划里的只读根。
    AuthorizedRead,
    /// 共享区：整棵共享根公用的只读落点。
    Shared,
    /// 数据边界的父目录（只授读属性）。
    Parent,
    /// 容器身份（派生 AppContainer SID）。
    ContainerIdentity,
    /// 授权台账（写 ACL 之前先落盘的那一份）。
    Ledger,
    /// 落点的强制完整性标签。
    IntegrityLabel,
    /// 本产品可执行文件（回环中继进程）。
    Relay,
}

impl FencePart {
    /// 目的：把这一环与落点/原因组成对外事实（文案在用户态渲染）。
    pub fn blocked(&self, path: PathBuf, why: String) -> FenceBlocked {
        FenceBlocked {
            part: *self,
            path,
            why,
        }
    }

    /// 目的：这一环**必要**吗——缺了这次命令在容器里起不来，或这次执行根本做不了该做的事。
    /// 约束：判据只有这一处；可选落点授不上只记事实，不牵动这次执行。
    pub fn necessary(&self) -> bool {
        !matches!(
            self,
            FencePart::AuthorizedRead | FencePart::Parent | FencePart::Shared
        )
    }
}

/// 目的：一个落点授不上的如实结论——**哪一环** + 哪个目录 + 缺什么前提（**怎么补**在用户态的文案单元）。
/// 约束：它是"必要落点授不上"这条路的唯一材料——裁决卡、回执与停会话警告都从它派生；
///   措辞由发现它的平台给（"解释器安装目录""祖先链"这类是机制词汇，不属于意图层）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FenceBlocked {
    /// 目的：哪一环授不上。
    pub part: FencePart,
    /// 目的：授不上的那个目录；没有具体目录的一环（容器身份 / 台账）= 空。
    pub path: PathBuf,
    /// 目的：缺什么前提（机制给的原话，例如写权限项的失败原因）。
    pub why: String,
}
