//! 目的：常驻服务、日志与隐秘的替身——注入服务面、记录日志、内存隐秘表与操作信任存储。
//! 管：服务启动与调用、可脚本化的清单刷新、停不下来的适配器、日志记录、隐秘读写、操作信任落盘与提问端口替身。
//! 不管：真实服务进程（`src/units/business/residents/detail/`）。
//! 联动：`src/units/business/residents/ports.rs`、`domain/trust.rs` 与 `src/units/secrets/ports.rs`；替身矩阵见 rules/testing/doubles.md。

use super::*;
use crate::kernel::api::types::{Ask, AskOutcome};
use crate::kernel::ports::AskUser;
use crate::units::business::catalog::secrets::api::{VaultEntries, VaultError};
use crate::units::business::residents::api::Operation;
use crate::units::business::residents::ports::OperationsRefresh;

/// 目的：默认的发现操作（echo，带 JSON Schema：工具面“原样声明”的断言要用它）。
pub(crate) fn fake_echo_operation() -> Operation {
    Operation {
        name: "echo".to_string(),
        description: "回显参数".to_string(),
        parameters: Some(serde_json::json!({
            "type": "object",
            "properties": { "x": { "type": "integer", "description": "一个整数" } },
            "required": ["x"]
        })),
    }
}

impl FakeServiceAdapter {
    pub(crate) fn new() -> FakeServiceAdapter {
        FakeServiceAdapter {
            calls: Arc::new(Mutex::new(Vec::new())),
            envs: Mutex::new(Vec::new()),
            paths: Mutex::new(Vec::new()),
            roots: Mutex::new(Vec::new()),
            policies: Mutex::new(Vec::new()),
            fences: Mutex::new(Vec::new()),
            start_ops: Mutex::new(vec![fake_echo_operation()]),
            refresh: Arc::new(Mutex::new(OperationsRefresh::NoChange)),
            on_call: Arc::new(Mutex::new(None)),
        }
    }
    /// 目的：start 时收到的注入项（断言 secrets 注入用）。
    pub(crate) fn envs(&self) -> Vec<(String, String)> {
        self.envs.lock().expect("锁").clone()
    }
    /// 目的：设置 start 时交回的操作清单（脚本化发现）。
    pub(crate) fn set_start_operations(&self, ops: Vec<Operation>) {
        *self.start_ops.lock().expect("锁") = ops;
    }
    /// 目的：让下一次刷新交回一份新操作清单（消费一次后回到未变化）。
    pub(crate) fn change_operations(&self, ops: Vec<Operation>) {
        *self.refresh.lock().expect("锁") = OperationsRefresh::Refreshed(ops);
    }
    /// 目的：让刷新持续失败（直到用 change_operations 给出一次成功验证）。
    pub(crate) fn fail_refresh(&self, why: &str) {
        *self.refresh.lock().expect("锁") = OperationsRefresh::Failed(why.to_string());
    }
    /// 目的：下一次实例调用开始时替换刷新状态（模拟调用期间收到通知 / 刷新失败）。
    pub(crate) fn refresh_on_next_call(&self, reply: OperationsRefresh) {
        *self.on_call.lock().expect("锁") = Some(reply);
    }
}

struct FakeServiceInstance {
    calls: Arc<Mutex<Vec<String>>>,
    env: Vec<(String, String)>,
    refresh: Arc<Mutex<OperationsRefresh>>,
    on_call: Arc<Mutex<Option<OperationsRefresh>>>,
}

impl crate::units::business::residents::ports::ServiceInstance for FakeServiceInstance {
    fn call(&mut self, op: &str, args: &serde_json::Value) -> Result<String, String> {
        if let Some(reply) = self.on_call.lock().expect("锁").take() {
            *self.refresh.lock().expect("锁") = reply;
        }
        self.calls.lock().expect("锁").push(format!("call:{}", op));
        let env: Vec<String> = self
            .env
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect();
        Ok(format!("{} {} {}", op, args, env.join(",")))
    }
    fn stop(&mut self) {
        self.calls.lock().expect("锁").push("stop".to_string());
    }
    fn take_refreshed_operations(&mut self) -> OperationsRefresh {
        let mut state = self.refresh.lock().expect("锁");
        match &*state {
            OperationsRefresh::Refreshed(_) => {
                let out = state.clone();
                *state = OperationsRefresh::NoChange;
                out
            }
            // 失败保持可重试：下一次检查仍是失败，直到测试给出一次成功的清单。
            OperationsRefresh::Failed(_) => state.clone(),
            OperationsRefresh::NoChange => OperationsRefresh::NoChange,
        }
    }
}

impl crate::units::business::residents::ports::ServiceAdapter for FakeServiceAdapter {
    fn id(&self) -> &str {
        "fake"
    }
    fn start(
        &self,
        spec: &crate::units::business::residents::ports::LaunchSpec,
    ) -> Result<
        (
            Box<dyn crate::units::business::residents::ports::ServiceInstance>,
            Vec<Operation>,
        ),
        String,
    > {
        self.calls
            .lock()
            .expect("锁")
            .push(format!("start:{}", spec.name));
        self.envs.lock().expect("锁").extend(spec.env.clone());
        self.paths.lock().expect("锁").push(spec.path.clone());
        self.roots.lock().expect("锁").push(spec.fence.paths(
            crate::kernel::api::fence::Access::Read,
            crate::kernel::api::fence::Reach::Tree,
        ));
        self.policies.lock().expect("锁").push(spec.policy);
        self.fences.lock().expect("锁").push(spec.fence.clone());
        Ok((
            Box::new(FakeServiceInstance {
                calls: Arc::clone(&self.calls),
                env: spec.env.clone(),
                refresh: Arc::clone(&self.refresh),
                on_call: Arc::clone(&self.on_call),
            }),
            self.start_ops.lock().expect("锁").clone(),
        ))
    }
}

/// 目的：一启动就“死”的假适配器——实例调用恒失败且 is_alive = false（崩溃检测用例用）。
pub(crate) struct DyingServiceAdapter;

impl crate::units::business::residents::ports::ServiceAdapter for DyingServiceAdapter {
    fn id(&self) -> &str {
        "dying"
    }
    fn start(
        &self,
        _spec: &crate::units::business::residents::ports::LaunchSpec,
    ) -> Result<
        (
            Box<dyn crate::units::business::residents::ports::ServiceInstance>,
            Vec<Operation>,
        ),
        String,
    > {
        Ok((
            Box::new(DyingServiceInstance),
            vec![Operation {
                name: "boom".to_string(),
                description: String::new(),
                parameters: None,
            }],
        ))
    }
}

struct DyingServiceInstance;

impl crate::units::business::residents::ports::ServiceInstance for DyingServiceInstance {
    fn call(&mut self, _op: &str, _args: &serde_json::Value) -> Result<String, String> {
        Err("服务进程已结束（EOF）".to_string())
    }
    fn stop(&mut self) {}
    fn is_alive(&self) -> bool {
        false
    }
}

// ---------- 常驻服务操作信任（ServiceTrustStore 的内存替身） ----------
/// 目的：ServiceTrustStore 的内存替身——可观察写入次数，可注入保存失败。
#[derive(Default)]
pub(crate) struct InMemoryServiceTrust {
    pub(crate) state: Mutex<crate::units::business::residents::domain::trust::ServiceTrust>,
    pub(crate) saves: Mutex<usize>,
    pub(crate) fail_save: Mutex<Option<String>>,
}

impl InMemoryServiceTrust {
    pub(crate) fn new() -> InMemoryServiceTrust {
        InMemoryServiceTrust::default()
    }
    pub(crate) fn saves(&self) -> usize {
        *self.saves.lock().expect("锁")
    }
    pub(crate) fn fail_save(&self, why: &str) {
        *self.fail_save.lock().expect("锁") = Some(why.to_string());
    }
    pub(crate) fn clear_fail_save(&self) {
        *self.fail_save.lock().expect("锁") = None;
    }
}

impl crate::units::business::residents::ports::ServiceTrustStore for InMemoryServiceTrust {
    fn load(
        &self,
    ) -> Result<crate::units::business::residents::domain::trust::ServiceTrust, String> {
        Ok(self.state.lock().expect("锁").clone())
    }
    fn save(
        &self,
        state: &crate::units::business::residents::domain::trust::ServiceTrust,
    ) -> Result<(), String> {
        if let Some(why) = self.fail_save.lock().expect("锁").clone() {
            return Err(why);
        }
        *self.state.lock().expect("锁") = state.clone();
        *self.saves.lock().expect("锁") += 1;
        Ok(())
    }
}

/// 目的：永远读不出信任记录的存储替身（装配期损坏文档 fail-closed 用例）。
pub(crate) struct FailingServiceTrust;

impl crate::units::business::residents::ports::ServiceTrustStore for FailingServiceTrust {
    fn load(
        &self,
    ) -> Result<crate::units::business::residents::domain::trust::ServiceTrust, String> {
        Err("services-trust.yaml 非法：模拟损坏".to_string())
    }
    fn save(
        &self,
        _state: &crate::units::business::residents::domain::trust::ServiceTrust,
    ) -> Result<(), String> {
        Ok(())
    }
}

// ---------- AskUser 端口替身（常驻服务差异卡） ----------
/// 目的：脚本化提问端口——记录每张问卡，按预设结果作答；可选在提问时触发一次回调（模拟裁决期间状态变化）。
pub(crate) struct ScriptedAsk {
    outcome: Mutex<AskOutcome>,
    asks: Mutex<Vec<Ask>>,
}

impl ScriptedAsk {
    pub(crate) fn new(outcome: AskOutcome) -> ScriptedAsk {
        ScriptedAsk {
            outcome: Mutex::new(outcome),
            asks: Mutex::new(Vec::new()),
        }
    }
    pub(crate) fn asks(&self) -> Vec<Ask> {
        self.asks.lock().expect("锁").clone()
    }
}

impl AskUser for ScriptedAsk {
    fn ask(&self, ask: &Ask) -> AskOutcome {
        self.asks.lock().expect("锁").push(ask.clone());
        self.outcome.lock().expect("锁").clone()
    }
    fn halt(&self, _why: &str) {}
}

/// 目的：阻塞型提问端口——ask 一直等到测试 release 才返回（验证提问期间不持运行锁 / 同服务单飞）。
/// 约束：等待条件（entered / released / outcome）必须同受一把 Mutex 保护，并只配这一个 Condvar。
///   std::sync::Condvar 只服务一把互斥锁：同一 Condvar 不能先以某把锁等待、再以另一把锁等待
///   （macOS pthread 会直接 panic「attempted to use a condition variable with two mutexes」，
///   其它平台同样是竞态）。所以 wait_entered 与 ask 都在 state 这一把锁上等待，
///   状态变化后 notify_all 唤醒所有等待者。
pub(crate) struct BlockingAsk {
    asks: Mutex<Vec<Ask>>,
    state: Mutex<BlockingAskState>,
    cv: std::sync::Condvar,
}

struct BlockingAskState {
    entered: bool,
    released: bool,
    outcome: AskOutcome,
}

impl BlockingAsk {
    pub(crate) fn new() -> BlockingAsk {
        BlockingAsk {
            asks: Mutex::new(Vec::new()),
            state: Mutex::new(BlockingAskState {
                entered: false,
                released: false,
                outcome: AskOutcome::NoAnswer,
            }),
            cv: std::sync::Condvar::new(),
        }
    }
    /// 目的：等到有调用线程真的进了 ask（卡片已发出、正阻塞等答）。
    pub(crate) fn wait_entered(&self) {
        let mut state = self.state.lock().expect("锁");
        while !state.entered {
            state = self.cv.wait(state).expect("锁");
        }
    }
    /// 目的：放行阻塞中的 ask，并指定它拿到的结果。
    pub(crate) fn release(&self, outcome: AskOutcome) {
        let mut state = self.state.lock().expect("锁");
        state.outcome = outcome;
        state.released = true;
        self.cv.notify_all();
    }
    pub(crate) fn asks(&self) -> Vec<Ask> {
        self.asks.lock().expect("锁").clone()
    }
}

impl AskUser for BlockingAsk {
    fn ask(&self, ask: &Ask) -> AskOutcome {
        self.asks.lock().expect("锁").push(ask.clone());
        let mut state = self.state.lock().expect("锁");
        state.entered = true;
        self.cv.notify_all();
        while !state.released {
            state = self.cv.wait(state).expect("锁");
        }
        state.outcome.clone()
    }
    fn halt(&self, _why: &str) {}
}

/// 目的：记录型日志 Spy——按顺序记下 (级别, 位置, 文案)，供“事实被记进日志”的断言。
#[derive(Default)]
pub(crate) struct RecordingLog {
    pub(crate) lines: std::sync::Mutex<Vec<(String, String, String)>>,
}

impl RecordingLog {
    /// 目的：空记录。
    pub(crate) fn new() -> RecordingLog {
        RecordingLog::default()
    }
    /// 目的：全部记录里是否有一条文案包含给定片段。
    pub(crate) fn has(&self, needle: &str) -> bool {
        self.lines
            .lock()
            .expect("锁")
            .iter()
            .any(|(_, _, m)| m.contains(needle))
    }
}

impl crate::kernel::ports::Log for RecordingLog {
    fn debug(&self, at: &str, msg: &str) {
        self.lines
            .lock()
            .expect("锁")
            .push(("debug".to_string(), at.to_string(), msg.to_string()));
    }
    fn info(&self, at: &str, msg: &str) {
        self.lines
            .lock()
            .expect("锁")
            .push(("info".to_string(), at.to_string(), msg.to_string()));
    }
    fn warn(&self, at: &str, msg: &str) {
        self.lines
            .lock()
            .expect("锁")
            .push(("warn".to_string(), at.to_string(), msg.to_string()));
    }
    fn error(&self, at: &str, msg: &str) {
        self.lines
            .lock()
            .expect("锁")
            .push(("error".to_string(), at.to_string(), msg.to_string()));
    }
}

// ---------- 隐秘字段（secrets）的内存存储替身 ----------
/// 目的：SecretStore 的内存替身——可观察写入次数与内容。
pub(crate) struct InMemorySecretStore {
    pub(crate) values: Mutex<VaultEntries>,
    pub(crate) saves: Mutex<usize>,
}

impl InMemorySecretStore {
    pub(crate) fn new() -> InMemorySecretStore {
        InMemorySecretStore {
            values: Mutex::new(VaultEntries::new()),
            saves: Mutex::new(0),
        }
    }
    pub(crate) fn saves(&self) -> usize {
        *self.saves.lock().expect("锁")
    }
}

impl crate::units::business::catalog::secrets::ports::SecretStore for InMemorySecretStore {
    fn load(&self) -> Result<VaultEntries, VaultError> {
        Ok(self.values.lock().expect("锁").clone())
    }
    fn save(&self, values: &VaultEntries) -> Result<(), VaultError> {
        *self.values.lock().expect("锁") = values.clone();
        *self.saves.lock().expect("锁") += 1;
        Ok(())
    }
    fn unlock(&self, _passphrase: &str) -> Result<VaultEntries, VaultError> {
        Ok(self.values.lock().expect("锁").clone())
    }
    fn init_with_passphrase(&self, _passphrase: &str) -> Result<VaultEntries, VaultError> {
        Ok(self.values.lock().expect("锁").clone())
    }
    fn set_recovery(&self, _passphrase: &str) -> Result<(), VaultError> {
        Ok(())
    }
    fn clear_recovery(&self) -> Result<(), VaultError> {
        Ok(())
    }
}

/// 目的：已构建的产品可执行文件（守门进程就是它自己）；没有就 None（跳过真实进程用例）。
/// 约束：门禁用 SOLOMNI_TEST_BIN 直接给路径（cargo check/clippy 可能移走 uplift 的副本）；单跑 cargo test 时按 target 布局找；只在 unix 的真实边界用例里引用，其它宿主不编译它。
#[cfg(unix)]
pub(crate) fn built_exe() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("SOLOMNI_TEST_BIN").map(std::path::PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    let me = std::env::current_exe().ok()?;
    let profile_dir = me.parent()?.parent()?;
    let name = if cfg!(windows) {
        "solomni.exe"
    } else {
        "solomni"
    };
    let p = profile_dir.join(name);
    p.is_file().then_some(p)
}

/// 目的：本机可用的 python（没有就 None，如实跳过需要解释器的用例）。
pub(crate) fn python() -> Option<&'static str> {
    for name in ["python", "python3"] {
        if let Ok(o) = std::process::Command::new(name)
            .arg("-c")
            .arg("print(1)")
            .output()
            && o.status.success()
        {
            return Some(name);
        }
    }
    None
}

// ---------- 常驻服务（MCP）的脚本化长驻会话替身 ----------
/// 目的：脚本化的长驻会话替身——按脚本逐行应答，并记录收到的每一行与关闭调用。
pub(crate) struct ScriptedHost {
    pub sent: Arc<Mutex<Vec<String>>>,
    pub(crate) replies: Mutex<Vec<String>>,
}

/// 目的：按测试产品根构造真实的连接登记处适配器（YAML 落盘细节收在替身/装配层，用例只经 ConnectionStore 端口）。
pub(crate) fn connection_store_from_root(
    root: &std::path::Path,
) -> Arc<dyn crate::units::business::residents::ports::ConnectionStore + Send + Sync> {
    let home = crate::entry::assembly::home_docs(root);
    Arc::new(crate::units::business::residents::detail::YamlConnections::new(home))
}

// ---------- S7 测试装配辅助：真实 YAML 定义存储 / 快速节拍 / 真实 vault 密钥源 ----------
/// 目的：测试装配用的真实 YAML 信任存储。
pub(crate) fn yaml_service_trust_store(
    home: Arc<dyn crate::units::resource::home::api::Home>,
) -> Arc<dyn crate::units::business::residents::ports::ServiceTrustStore + Send + Sync> {
    Arc::new(crate::units::business::residents::detail::YamlServiceTrust::new(home))
}

/// 目的：测试装配用的真实 YAML 连接登记存储。
pub(crate) fn yaml_connections_store(
    home: Arc<dyn crate::units::resource::home::api::Home>,
) -> Arc<dyn crate::units::business::residents::ports::ConnectionStore + Send + Sync> {
    Arc::new(crate::units::business::residents::detail::YamlConnections::new(home))
}

/// 目的：测试用缩短常驻服务定义对账节拍。
pub(crate) fn with_fast_residents_timing(
    r: crate::units::business::residents::service::ResidentsService,
) -> Result<crate::units::business::residents::service::ResidentsService, String> {
    r.with_timing(
        crate::units::business::residents::service::ResidentsTiming {
            stable_window: std::time::Duration::from_millis(120),
            debounce: std::time::Duration::from_millis(20),
            max_debounce: std::time::Duration::from_millis(80),
            healthy_interval: std::time::Duration::from_millis(80),
            degraded_interval: std::time::Duration::from_millis(50),
            retry_interval: std::time::Duration::from_millis(50),
        },
    )
}

/// 目的：真实 vault 测试的固定 KEK 来源。
pub(crate) struct TestVaultKey {
    key: Mutex<Option<[u8; 32]>>,
}

impl TestVaultKey {
    pub(crate) fn new() -> Arc<TestVaultKey> {
        Arc::new(TestVaultKey {
            key: Mutex::new(None),
        })
    }
}

impl crate::units::business::catalog::secrets::detail::vault::VaultKeySource for TestVaultKey {
    fn load(
        &self,
    ) -> Result<
        Option<crate::kernel::api::crypto::Key>,
        crate::units::business::catalog::secrets::api::VaultError,
    > {
        Ok(self
            .key
            .lock()
            .expect("锁")
            .map(crate::kernel::api::crypto::Key::from_bytes))
    }
    fn store(
        &self,
        key: &crate::kernel::api::crypto::Key,
    ) -> Result<(), crate::units::business::catalog::secrets::api::VaultError> {
        *self.key.lock().expect("锁") = Some(*key.as_bytes());
        Ok(())
    }
}

/// 目的：测试装配的真实 VaultStore 存储端口。
pub(crate) fn vault_store_for(
    root: &std::path::Path,
    source: Arc<TestVaultKey>,
) -> Arc<dyn crate::units::business::catalog::secrets::ports::SecretStore + Send + Sync> {
    Arc::new(
        crate::units::business::catalog::secrets::detail::vault::VaultStore::new(
            crate::entry::assembly::home_docs(root),
            source,
        ),
    )
}

/// 目的：测试装配的真实 vault 入站面。
pub(crate) fn vault_secret_ops(
    modules: Vec<crate::units::business::catalog::modules::api::Module>,
    root: &std::path::Path,
    source: Arc<TestVaultKey>,
) -> Arc<dyn crate::units::business::catalog::secrets::api::SecretOps + Send + Sync> {
    let modules = test_modules(Arc::new(VecSource(modules)));
    crate::entry::assembly::secrets_with(modules, vault_store_for(root, source))
        .expect("装真实 vault 入站面")
}

/// 目的：可计数摘要校验次数的 vault 存储替身（验证一次状态视图只做一次外部摘要校验）。
pub(crate) struct CountingFingerprintStore {
    inner: InMemorySecretStore,
    fingerprint: Mutex<Option<String>>,
    fingerprint_reads: Mutex<usize>,
}

impl CountingFingerprintStore {
    pub(crate) fn new() -> CountingFingerprintStore {
        CountingFingerprintStore {
            inner: InMemorySecretStore::new(),
            fingerprint: Mutex::new(None),
            fingerprint_reads: Mutex::new(0),
        }
    }
    pub(crate) fn set_fingerprint(&self, value: &str) {
        *self.fingerprint.lock().expect("锁") = Some(value.to_string());
    }
    pub(crate) fn fingerprint_reads(&self) -> usize {
        *self.fingerprint_reads.lock().expect("锁")
    }
    pub(crate) fn reset_fingerprint_reads(&self) {
        *self.fingerprint_reads.lock().expect("锁") = 0;
    }
}

impl crate::units::business::catalog::secrets::ports::SecretStore for CountingFingerprintStore {
    fn load(&self) -> Result<VaultEntries, VaultError> {
        self.inner.load()
    }
    fn save(&self, values: &VaultEntries) -> Result<(), VaultError> {
        self.inner.save(values)
    }
    fn unlock(&self, passphrase: &str) -> Result<VaultEntries, VaultError> {
        self.inner.unlock(passphrase)
    }
    fn init_with_passphrase(&self, passphrase: &str) -> Result<VaultEntries, VaultError> {
        self.inner.init_with_passphrase(passphrase)
    }
    fn set_recovery(&self, passphrase: &str) -> Result<(), VaultError> {
        self.inner.set_recovery(passphrase)
    }
    fn clear_recovery(&self) -> Result<(), VaultError> {
        self.inner.clear_recovery()
    }
    fn fingerprint(&self) -> Result<Option<String>, VaultError> {
        *self.fingerprint_reads.lock().expect("锁") += 1;
        Ok(self.fingerprint.lock().expect("锁").clone())
    }
    fn tracks_fingerprint(&self) -> bool {
        true
    }
    fn invalidate(&self) {}
}

/// 目的：常驻服务并发 race 用的信任读栅栏（读先取旧值再阻塞；写照常发布）。
struct ResidentReadGate {
    state: Mutex<(bool, bool)>,
    cv: std::sync::Condvar,
}

/// 目的：带一次性读栅栏的常驻服务信任存储替身（读先取旧值再阻塞，写照常落盘）。
pub(crate) struct GatedServiceTrust {
    inner: InMemoryServiceTrust,
    gate: Arc<ResidentReadGate>,
    block_next: std::sync::atomic::AtomicBool,
}

/// 目的：构造常驻服务信任读 race 替身。
pub(crate) fn gated_service_trust() -> GatedServiceTrust {
    GatedServiceTrust {
        inner: InMemoryServiceTrust::new(),
        gate: Arc::new(ResidentReadGate {
            state: Mutex::new((false, false)),
            cv: std::sync::Condvar::new(),
        }),
        block_next: std::sync::atomic::AtomicBool::new(false),
    }
}

/// 目的：构造一份带指定模块服务操作批准记录的信任快照（供外部变化预检回归）。
pub(crate) fn service_trust_approving(
    module: &str,
    name: &str,
    op: &Operation,
) -> crate::units::business::residents::domain::trust::ServiceTrust {
    let mut trust = crate::units::business::residents::domain::trust::ServiceTrust::default();
    trust
        .approve(module, name, std::slice::from_ref(op))
        .expect("批准测试操作");
    trust
}

impl GatedServiceTrust {
    /// 目的：让下一次信任读在取到旧值后阻塞（只消费一次）。
    pub(crate) fn arm(&self) {
        self.block_next
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    /// 目的：等待读线程进入阻塞。
    pub(crate) fn wait_entered(&self) {
        let mut s = self.gate.state.lock().expect("锁");
        while !s.0 {
            s = self.gate.cv.wait(s).expect("锁");
        }
    }
    /// 目的：放行被阻塞的读线程。
    pub(crate) fn release(&self) {
        let mut s = self.gate.state.lock().expect("锁");
        s.1 = true;
        self.gate.cv.notify_all();
    }
}

impl crate::units::business::residents::ports::ServiceTrustStore for GatedServiceTrust {
    fn load(
        &self,
    ) -> Result<crate::units::business::residents::domain::trust::ServiceTrust, String> {
        let out = self.inner.load();
        if self
            .block_next
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            let mut s = self.gate.state.lock().expect("锁");
            s.0 = true;
            self.gate.cv.notify_all();
            while !s.1 {
                s = self.gate.cv.wait(s).expect("锁");
            }
        }
        out
    }
    fn save(
        &self,
        state: &crate::units::business::residents::domain::trust::ServiceTrust,
    ) -> Result<(), String> {
        self.inner.save(state)
    }
    fn watch_roots(&self) -> Vec<PathBuf> {
        self.inner.watch_roots()
    }
}
