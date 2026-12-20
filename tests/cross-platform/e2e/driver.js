// e2e 驱动（L4，由 orchestrator.js 调起）：隔离根内跑，绝不动真实 .home/ 与 session/。
// 覆盖：agent 登记处 → 推荐复用 → 单 agent（1 个 agent 带多模块）+ 内置 write 落私沙箱
//       → 协作（非代拟）跑完交付 → 代拟（复用+组装）确认后名单写回 meta 并建出沙箱
//       → 外部工具 cwd / 绝对路径 / 自由格式补丁 / 正文+信封 / 原生多调用（协议形状由假供应商核对）
//       → MCP 常驻服务：模块声明的服务操作进工具面，经真进程调用，回执与本地计算的摘要对账。
//       → 通用资产：PNG / MP4 上传 → 提交文件预览给媒体类型 / 指纹 / 大小，二进制产物走 work_add + work_commit + work_push。
//       → 父死子亡：核心被强杀后，常驻服务的进程跟着消失（最后一步，核心一死就没有后续场景了）。
//       → 代理模式：核心自己挑人、建子工作、转达，来源如实落档，停止即全停。
const BASE = process.env.E2E_BASE || 'http://127.0.0.1:3099';
// 假供应商端口由编排器指定：本机可能残留上一次的进程，固定端口会让驱动打到旧的那个。
const MOCK_BASE = process.env.E2E_MOCK_BASE || 'http://127.0.0.1:8397';
const fs = require('fs');
const path = require('path');
const { PNG_1X1_BASE64, MP4_FTYP_HEX } = require('../../fixtures/assets.js');
// 夹具根：本目录下的 root/（隔离根：prompts/、.home、modules 都在里面）。
const ROOT = path.join(__dirname, 'root');
// 执行环境是创建时的必填声明：e2e 统一用本机围栏档（真机围栏用例另走环境变量）。
const HOST_SANDBOX = { policy: 'host', params: {}, pins: {} };
// 本机围栏能不能用（Windows 未授权时 host 不可选）：安全模式改走无沙箱档，真机围栏跑完整版本。
let FENCED = true;

/* 动作只有一个入口 /api/commands/{id}：这里把"某会话的动作"包一层，session_id 自动带上。 */
const act = (sid, id, body) => api('POST', '/api/commands/' + id, Object.assign({ session_id: sid }, body || {}));
/* 登记处动作不跟会话走：直接打动作端点（不带 session_id）。 */
const reg = (id, body) => api('POST', '/api/commands/' + id, body || {});

/** 取状态并**顺手答掉挡路的卡**：任何等待循环都必须过它——没人答卡就是"不点不继续"，会永远挂着。 */
async function stateOk() {
  const s = await api('GET', '/api/state');
  const holder = (((s.json && s.json.sessions) || []).find((x) => x.pending && x.pending.gate === 'tool_ask'));
  if (holder) {
    console.log('    [诊断] 顺手答 tool_ask：sid=' + holder.sid + ' id=' + holder.pending.id);
    await act(holder.sid, 'answer_card', { card: holder.pending.id, option: 'fence_unfenced_once', note: '' });
  }
  return s;
}

/** 并发答卡泵：动作在飞的时候（`send_message` 要等整次生成结束才返回）也要能答卡——
 *  否则生成卡在"等用户答卡"上、驱动卡在动作上，双方互等。CI 上这类卡不出现，泵只是空转。
 *  用 `unref` 让定时器不吊住进程。 */
function startCardPump() {
  let pumping = false;
  const t = setInterval(() => {
    // 慢机上上一次还没回来就不再叠请求：否则一条卡死的连接会叠出成百上千个 fetch。
    if (pumping) return;
    pumping = true;
    stateOk().catch(() => {}).finally(() => { pumping = false; });
  }, 300);
  if (t.unref) t.unref();
  return t;
}
startCardPump();

async function api(method, p, body) {
  // 请求本身必须有上限：卡在一条永不回来的 HTTP 上会让驱动不退出、整个 job 被 30 分钟超时掐掉。
  // 生成类动作可能合法地跑很久，给 120s；普通状态 / 历史读取远小于它。
  const go = () => {
    const signal = typeof AbortSignal !== 'undefined' && AbortSignal.timeout
      ? AbortSignal.timeout(120000)
      : undefined;
    return fetch(BASE + p, {
      method,
      headers: { 'Content-Type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal,
    });
  };
  let r;
  try {
    r = await go();
  } catch (e) {
    // 只对 GET 做一次短重试：Windows 上偶发的连接重置不应让整条驱动挂掉；
    // 生成类 POST 重试可能重复副作用，不做。
    if (method !== 'GET') throw e;
    console.log('    [重试] GET ' + p + ' 失败一次：' + e.message);
    await new Promise((res) => setTimeout(res, 200));
    r = await go();
  }
  const text = await r.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text };
}
/** 上传一份文件（可续传分片协议 upload_begin → upload_chunk → upload_finish）；返回最后一次动作的 {status,json,text}。 */
async function upload(sid, name, buf, overwrite = false) {
  const begin = await api('POST', '/api/commands/upload_begin', { session_id: sid, name, size: buf.length, overwrite: !!overwrite });
  if (begin.status !== 200 || !begin.json || begin.json.uploaded === false) return begin;
  const id = begin.json.upload_id;
  let offset = begin.json.received || 0;
  const step = Math.max(1, Math.min(begin.json.chunk_bytes || (1024 * 1024), 1024 * 1024));
  while (offset < buf.length) {
    const end = Math.min(buf.length, offset + step);
    const r = await api('POST', '/api/commands/upload_chunk', { upload_id: id, offset, data_base64: buf.subarray(offset, end).toString('base64') });
    if (r.status !== 200) return r;
    offset = r.json.received;
  }
  return api('POST', '/api/commands/upload_finish', { upload_id: id, overwrite: !!overwrite });
}
let failed = 0;
function assert(cond, label, extra) {
  if (!cond) failed++;
  console.log((cond ? 'PASS ' : 'FAIL ') + label + (cond || extra === undefined ? '' : ' :: ' + extra));
}
/** pid 还活着吗（0 号信号只探存在，不送信号）。 */
function pidAlive(pid) {
  try { process.kill(pid, 0); return true; } catch { return false; }
}
/** 等服务把自己的 pid 写进文件（到点返回 0）。 */
async function waitPidFile(file, ms) {
  const deadline = Date.now() + ms;
  for (;;) {
    try {
      const pid = Number(String(fs.readFileSync(file, 'utf8')).trim());
      if (pid > 0) return pid;
    } catch {}
    if (Date.now() > deadline) return 0;
    await new Promise((r) => setTimeout(r, 50));
  }
}
/** 等这个 pid 消失（到点返回 false）。 */
async function waitPidGone(pid, ms) {
  const deadline = Date.now() + ms;
  for (;;) {
    if (!pidAlive(pid)) return true;
    if (Date.now() > deadline) return false;
    await new Promise((r) => setTimeout(r, 50));
  }
}
/** 会话身份目录（`meta.yaml` / 转录）：工作区不再在这里，只有会话自己的东西。 */
const sessionDir = (name) => path.join(ROOT, 'data', 'session', name);
/** 工作区根（记录 `workspace.yaml` / 版本库 `.work` / 产品内共享区 `work`）：工作台策略与共享区都归它。 */
const wsDir = (name) => path.join(ROOT, 'data', 'workspaces', name);
/** 一棵会话树的目录：各 agent 私沙与工作副本都在它下面。 */
const treeDir = (workspace, tree) => path.join(wsDir(workspace), 'trees', tree);
/** 无外部根的会话统一落产品默认工作区（固定 id `default`，对应 workspace::DEFAULT_WORKSPACE_ID）：
 *  工作区 id 不再等于会话名，树名才是根会话名。 */
const DEFAULT_WS = 'default';
/** 无根会话的树目录：默认工作区下按树名（= 根会话名）取。 */
const dir = (name) => treeDir(DEFAULT_WS, name);
/** 两个绝对路径是不是同一落点：Windows 大小写不敏感、分隔符统一（核心存的是 native 绝对路径）。 */
const samePath = (a, b) =>
  path.resolve(String(a || '')).toLowerCase().replace(/\\/g, '/') ===
  path.resolve(String(b || '')).toLowerCase().replace(/\\/g, '/');
/** 读夹具记录里的一行 YAML 标量（只服务测试自己的 `key: value` 形状）：处理单/双引号与行尾注释。 */
function yamlScalar(text, key) {
  const m = String(text || '').match(new RegExp('^' + key + ':\\s*(.*)$', 'm'));
  if (!m) return '';
  const raw = m[1].trim();
  if (!raw) return '';
  if (raw.startsWith("'") && raw.endsWith("'")) return raw.slice(1, -1).replace(/''/g, "'");
  if (raw.startsWith('"') && raw.endsWith('"')) {
    try { return JSON.parse(raw); } catch {}
  }
  return raw.replace(/\s+#.*$/, '').trim();
}
/** 回执里 shell 自己打的落脚点那一行（视图写法与真实路径都可能是它）。 */
function pwdLine(text) {
  const m = String(text || '').match(/^PWD=(.+?)[ \t]*$/m);
  return m ? m[1] : '';
}
/** 判这行 PWD 与真实私有沙箱同落点：允许宿主真实路径，也允许「任意盘符字母 + 视图写法」。
 *  视图盘盘符按实例分配（并发时不确定），所以只判 `trees/<树>/<agent>` 之后的后缀，不硬编码盘符。 */
function sameSandboxCwd(shown, hostPrivate) {
  const raw = String(shown || '').trim();
  if (!raw) return false;
  if (samePath(raw, hostPrivate)) return true;
  const view = raw.replace(/\\/g, '/').toLowerCase();
  if (!/^[a-z]:\//.test(view)) return false;
  const host = path.resolve(String(hostPrivate)).replace(/\\/g, '/').toLowerCase();
  const cut = host.lastIndexOf('/trees/');
  const suffix = cut >= 0 ? host.slice(cut) : '/' + path.basename(host);
  return view.endsWith(suffix);
}
/** 假供应商那一侧看到的最后一条请求（它记下了消息形状）：原生通道的协议形状只能在这里验。 */
/** 读假供应商那一侧的回环命中账（按标记计数）。 */
async function relayHits() {
  try {
    const r = await fetch(MOCK_BASE + '/__relay');
    const j = await r.json();
    return (j && j.hits) || {};
  } catch (e) {
    return {};
  }
}

/** 本机能不能把 NetPolicy::Local 落成端口级回环中继：看能力面的**实际声明**，不按平台写死
 *  （判据在 src/units/business/tools/domain/host_exec.rs 按 local_relay_available() 决定）。 */
async function localRelayCapable() {
  const tiers = await api('GET', '/api/tiers');
  const policies = (tiers.json && tiers.json.tiers && tiers.json.tiers.policies) || [];
  const host = policies.find((p) => p.decl && p.decl.id === 'host');
  return ((host && host.decl.capabilities) || []).includes('net_local_ports');
}

async function mockSeen() {
  try {
    const r = await fetch(MOCK_BASE + '/__seen');
    return await r.json();
  } catch {
    return null;
  }
}
/** 等某会话的**裁决卡**出现（卡片 id 从快照取）：回答按卡认，不按文本猜。 */
async function waitCard(sid, ms) {
  const deadline = Date.now() + (ms || 15000);
  for (;;) {
    const s = await stateOk();
    const v = ((s.json && s.json.sessions) || []).find((x) => x.sid === sid);
    if (v && v.pending && v.pending.type === 'decision_card') return v.pending;
    if (Date.now() > deadline) return null;
    await new Promise((r) => setTimeout(r, 50));
  }
}
/** 等这条会话**这一段收尾**：不在跑，且流水连着几拍没有再长。
 *  回答是**直路**（先落定、处置脱离调用方跑），所以"回答返回"不等于"这一段跑完"——
 *  客户端要接着跟到它收尾，才谈得上断言后续（讨论 / 关卡 / 转录）。
 *  判据用两个：见过"在跑"（脱离调用方那一段真的起来了）或流水长过（那一答本身也落盘）；
 *  之后要连着 8 拍（约 0.8s）没新事实才算收尾——快慢通道都不误判。
 *  代拟名单那一关的处置在核心线程上同步走完（从没"在跑"）：给 1.5s 的宽限再收，别把它当没收尾。 */
async function settleSegment(sid, ms) {
  const started = Date.now();
  const deadline = started + (ms || 60000);
  let last = -1;
  let quiet = 0;
  let sawRunning = false;
  let seenGate = '';
  for (;;) {
    const s = await stateOk();
    const v = ((s.json && s.json.sessions) || []).find((x) => x.sid === sid);
    const h = await api('GET', '/api/history/' + encodeURIComponent(sid));
    const len = ((h.json && h.json.events) || []).length;
    if (v && v.running) sawRunning = true;
    const anyPend = (((s.json && s.json.sessions) || []).find((x) => x.pending) || {});
    if (anyPend.pending && anyPend.pending.gate !== seenGate) {
      seenGate = anyPend.pending.gate;
      console.log('    [诊断] 有待答卡：sid=' + anyPend.sid + ' gate=' + seenGate + ' id=' + anyPend.pending.id
        + ' 选项=' + JSON.stringify((anyPend.pending.options || []).map((o) => o.id)));
    }
    const holder = (((s.json && s.json.sessions) || []).find((x) => x.pending && x.pending.gate === 'tool_ask'));
    if (holder) {
      // 围栏必要落点授不上的卡会挂在**跑工具的那一席**上（可能是子会话），不是主会话：扫全部会话才答得到。
      // 没人答它就永远收不了尾；夹具选"本轮无围栏跑一次"（CI 上这张卡不出现），回执会如实标为无围栏。
      await act(holder.sid, 'answer_card', { card: holder.pending.id, option: 'fence_unfenced_once', note: '' });
    }
    if (v && !v.running && len === last) quiet++;
    else quiet = 0;
    last = len;
    if (!(v && v.running) && quiet >= 8 && (sawRunning || Date.now() - started > 1500)) return true;
    if (Date.now() > deadline) return false;
    await new Promise((r) => setTimeout(r, 100));
  }
}

/** 按**选项 id** 回答当前那张卡（+ 可选附言）：回答只有这一条命令。
 *  回答之后**跟到这一段收尾**（回答是直路，见 settleSegment）——下面的断言都建立在"这一段已经跑完"上。 */
async function answer(sid, option, note) {
  const card = await waitCard(sid);
  assert(!!card, '有待答的裁决卡：' + sid, JSON.stringify(card));
  if (!card) return { status: 0, text: 'no card' };
  const r = await act(sid, 'answer_card', { card: card.id, option: option, note: note || '' });
  assert(await settleSegment(sid, 90000), '回答之后这一段要收尾：' + sid);
  return r;
}

/** 限时等一个请求收尾：超时记失败并返回（不让整个驱动被一次卡死拖挂）。 */
async function settle(p, ms, label) {
  let done = false;
  const r = await Promise.race([
    p.then((x) => { done = true; return x; }),
    new Promise((res) => setTimeout(() => res(null), ms)),
  ]);
  if (!done) assert(false, label + '：生成未在限时内收尾', '');
  return r;
}

/** 产品认为可选的虚拟根名（vm 策略 guest 参数的值域 = provision 清单里装齐的那些，没装齐的不进值域）。 */
async function vmGuestNames() {
  const t = await api('GET', '/api/tiers');
  const pol = ((((t.json || {}).tiers || {}).policies) || []).find((p) => p.decl && p.decl.id === 'vm');
  const spec = ((((pol || {}).decl || {}).params) || {}).guest || {};
  return Array.isArray(spec.values) ? spec.values : [];
}

/** guest 诊断的原始报告（只读诊断；虚拟机档才有内容，别的档如实报错）。 */
let lastDiag = '';
async function diagnose(sid) {
  const d = await act(sid, 'guest_diagnose', {});
  lastDiag = d.status + ' ' + String(d.text).slice(0, 240);
  return d.json || {};
}
/** guest 诊断里的进程表。 */
async function guestProcesses(sid) {
  return (await diagnose(sid)).processes || [];
}
/** 等 guest 里出现（或消失）匹配 re 的进程：命中返回进程数组/true，到点返回 null/false。 */
async function waitGuestProcess(sid, re, ms, absent) {
  const until = Date.now() + (ms || 20000);
  for (;;) {
    const ps = await guestProcesses(sid);
    const hit = ps.filter((x) => re.test(String(x.args || '') + ' ' + String(x.comm || '')));
    if (absent) {
      if (hit.length === 0) return true;
    } else if (hit.length > 0) {
      return hit;
    }
    if (Date.now() > until) return absent ? false : null;
    await new Promise((r) => setTimeout(r, 400));
  }
}
/** 等某会话落出一条名为 name 的工具行（工具真跑完才落盘）。 */
async function waitToolRow(sid, name, ms) {
  const until = Date.now() + (ms || 60000);
  for (;;) {
    const ls = await lines(sid);
    const hit = ls.filter((l) => l.tool && l.tool.name === name).pop();
    if (hit) return hit;
    if (Date.now() > until) return null;
    await new Promise((r) => setTimeout(r, 300));
  }
}
/** 等某会话的运行态变成 want（运行态是推的短事件，快照里是对账副本）。 */
async function waitRunning(sid, want, ms) {
  const until = Date.now() + (ms || 60000);
  for (;;) {
    const s = await stateOk();
    const v = ((s.json && s.json.sessions) || []).find((x) => x.sid === sid);
    if (!!(v && v.running) === !!want) return true;
    if (Date.now() > until) return false;
    await new Promise((r) => setTimeout(r, 200));
  }
}
/** 该工作的转录行（从落盘流水取）。 */
async function lines(sid) {
  const r = await api('GET', '/api/history/' + encodeURIComponent(sid));
  const out = [];
  for (const ev of (r.json && r.json.events) || []) {
    if (ev.type === 'transcript') for (const l of ev.lines || []) out.push(l);
  }
  return out;
}
/** 产品进程簿里当前还活着的长驻子进程（`/api/processes` 的观察面；跨平台，不依赖 pgrep/tasklist）。 */
async function liveProcs() {
  const r = await api('GET', '/api/processes');
  return (((r.json && r.json.procs) || []).filter((p) => p && p.alive));
}
/** 等某类长驻子进程在进程簿里不再有存活条目（到点返回 false）。 */
async function waitNoLiveProc(pred, ms) {
  const until = Date.now() + (ms || 60000);
  for (;;) {
    const hit = (await liveProcs()).filter(pred);
    if (hit.length === 0) return true;
    if (Date.now() > until) return false;
    await new Promise((res) => setTimeout(res, 200));
  }
}

/** 等一个刚删除的目录从盘上消失（到点返回 false）——删会话后的销毁 / 清盘是异步收尾，不能用固定 1.5 s 抢跑。 */
async function waitDirGone(path, ms) {
  const until = Date.now() + (ms || 30000);
  for (;;) {
    if (!fs.existsSync(path)) return true;
    if (Date.now() > until) return false;
    await new Promise((res) => setTimeout(res, 200));
  }
}

/** 段间共用：走完审查关卡（协作的必经一步：整理完停在待审，用户明确开工才推进）。 */
  /** 走完审查关卡：整理完停在待审，用户回一句**明确的开工**才推进（协作的必经一步）。 */
async function approvePlan(name) {
  const r = await answer(name, 'plan_say', '同意开工，按方案推进。');
  assert(r.status === 200, '审查关卡：明确开工', r.text.slice(0, 200));
  return [];
}

/* ---------- 段间共用：把转录行读成"人看到的文本"，并等裁决/交付 ----------
 * 只读事实、不含断言，所以放在旅程外面；段里只写"这一段承诺什么"。
 */
const all = (sid) => lines(sid);
/** 一行 → 文本：**行身份在结构化字段里**（speaker / verb / kind），正文里没有标签——
 * 与 core 的 LineView::render 同一拼法（断言因此读"人看到的文本"）。 */
function renderLine(l) {
  const text = String(l.line || '');
  const speaker = String(l.speaker || '');
  const verb = String(l.verb || '');
  if (l.kind === 'round') return '[' + speaker + ' ' + text + ']';
  const label = speaker ? (verb ? speaker + ':' + verb : speaker) : '';
  if (!label) return text;
  return text ? '[' + label + '] ' + text : '[' + label + ']';
}
const joined = (ls) => ls.map(renderLine).join('\n');
/** 全部事件（notice / delivery / ended 这些不是转录行，得从这里看）。 */
async function eventsOf(sid) {
  const r = await api('GET', '/api/history/' + encodeURIComponent(sid));
  return (r.json && r.json.events) || [];
}

/** 等一张**推来**的裁决（Decision：短暂事件，只在**事件台**上、不落盘）：驱动据此点「继续」。 */
async function waitForDecision(sid, kind, ms = 60000) {
  const until = Date.now() + ms;
  for (;;) {
    const r = await api('GET', '/api/events?sid=' + encodeURIComponent(sid) + '&since=0');
    const ev = JSON.stringify((r.json && r.json.lines) || []);
    if (ev.includes('"kind":"' + kind + '"')) return ev;
    if (Date.now() > until) return ev;
    await new Promise((res) => setTimeout(res, 500));
  }
}

/** 等链驱动跑完：节点在**自己的子会话**里跑，父会话的交付是异步产生的。 */
async function waitForDelivery(sid, ms = 90000) {
  const until = Date.now() + ms;
  for (;;) {
    const ev = await eventsOf(sid);
    if (JSON.stringify(ev).includes('delivery')) return ev;
    if (Date.now() > until) return ev;
    await new Promise((r) => setTimeout(r, 500));
  }
}


/* ---------- 旅程选择（E2E_JOURNEY）：按 tests/journeys/index.js 的声明一段一段跑 ----------
 * 空 = 全跑（CI 的默认形态）。给 id 就以 deps 把前置段一起带出来——
 * e2e 共用一份夹具与一串会话状态，只跑后面一段会缺前面留下的工作。
 */
const { BY_ID: JOURNEY_BY_ID, withDeps, selfCheck: journeysSelfCheck } = require('../../journeys/index.js');
const wantJourneys = String(process.env.E2E_JOURNEY || '').split(',').map((s) => s.trim()).filter(Boolean);
const journeysBad = journeysSelfCheck();
if (journeysBad.length) { console.log('FAIL ' + journeysBad.join('；')); process.exit(2); }
for (const id of wantJourneys) {
if (!JOURNEY_BY_ID.has(id)) {
  console.log('FAIL 未知旅程：' + id + '（可选：' + [...JOURNEY_BY_ID.keys()].join(' ') + '）');
  process.exit(2);
}
}
const selectedJourneys = wantJourneys.length ? withDeps(wantJourneys) : null;
if (selectedJourneys) {
console.log('[journey] 选中 ' + wantJourneys.join(',') + '（带上前置共 ' + selectedJourneys.size + ' 段）');
}

/** 跨段共享：单 agent 那段建的工作，上传那段继续用（依赖关系写在 journeys 的 deps 里）。 */
let name1;

/** 一个旅程一段：没选中就显式跳过——静默跳过会让"跑了"与"没跑"看起来一样。 */
async function journey(id, fn) {
if (selectedJourneys && !selectedJourneys.has(id)) {
  const title = (JOURNEY_BY_ID.get(id) || {}).title || '';
  console.log('[journey] 跳过 ' + id + '（' + title + '）');
  return;
}
await fn();
}

(async () => {
for (let i = 0; i < 60; i++) {
  try { const s = await stateOk(); if (s.status === 200) break; } catch {}
  await new Promise((r) => setTimeout(r, 250));
}
const st = await stateOk();
assert(st.status === 200 && Array.isArray(st.json.agents), 'GET /api/state 带 agents', st.text.slice(0, 120));
// 创建会话必选执行环境：优先本机围栏档；这台机器没授权写 ACL 时它不可选，安全模式改用无沙箱档。
const tiers = await api('GET', '/api/tiers');
const hostView = ((((tiers.json || {}).tiers || {}).policies) || []).find((p) => p.decl && p.decl.id === 'host');
FENCED = !!(hostView && hostView.available);
if (!FENCED) {
  // 没有可用的文件围栏 = 没有版本控制工作台：L4 的旅程（资产、协作、外部工作区）全都依赖它。
  // 安全模式不写本机权限项，所以这里如实跳过，而不是把整条旅程降成另一套语义再假装跑过。
  console.log('[探针] 本机围栏未授权（安全模式）：L4 需要带围栏的版本控制工作台，跳过；用 node run-tests.js --fence-live 跑完整 e2e');
  console.log('E2E-DONE exitCode=0');
  // 与正常收尾同一条路：先让在途 fetch / 定时器落定再退，直接 process.exit 会在 Windows 上撞 libuv 的句柄断言。
  process.exitCode = 0;
  setTimeout(() => process.exit(0), 250);
  return;
}

await journey('registry', async () => {
// 登记处：一个供应商 + 两个模型
const st = await api('GET', '/api/state');
if (st.json && st.json.vault === 'locked') {
  const init = await reg('init_secrets', { passphrase: 'e2e-vault-passphrase' });
  assert(init.status === 200, '初始化测试 vault（无平台密钥库时的显式口令）', init.text.slice(0, 200));
}
assert((await reg('upsert_provider', { id: 'mock', base_url: MOCK_BASE + '/v1', api_key: 'k' })).status === 200, '登记供应商');
// 假供应商按**手写信封**回话（见 mock.js）：这里显式选信封，别用缺省 native。
assert((await reg('upsert_model', { id: 'm1', name: 'M1', api_model: 'm1', provider: 'mock', note: '', tools: 'envelope' })).status === 200, '登记模型 m1');
assert((await reg('upsert_model', { id: 'm2', name: 'M2', api_model: 'm2', provider: 'mock', note: '', tools: 'envelope' })).status === 200, '登记模型 m2');
assert((await reg('set_core_model', { id: 'm1' })).status === 200, '设核心默认 m1');
assert((await reg('upsert_agent', { name: '单兵', modules: ['summarizer'], model: 'm1', note: 'e2e' })).status === 200, '登记 agent 单兵');
assert((await reg('upsert_agent', { name: '双子', modules: ['research', 'reviewer'], model: 'm2', note: 'e2e 多模块' })).status === 200, '登记 agent 双子（2 模块 / m2）');

});

await journey('suggest', async () => {
// 推荐：核心优先复用登记处里的 agent（不代拟模型）
const sug = await api('POST', '/api/suggest-models', { task: '调研并总结', kind: 'single' });
assert(sug.status === 200, 'POST /api/suggest-models(kind=single)', sug.text.slice(0, 160));
const rec = (sug.json && sug.json.agents && sug.json.agents[0]) || {};
assert(rec.reuse === true, '复用项带 reuse=true', JSON.stringify(rec));
assert(rec.name === '双子' && rec.model === 'm2', '复用沿用登记处的模型（不代拟）', JSON.stringify(rec));
assert((rec.modules || []).join() === 'research,reviewer', '复用带全部模块（不截断）', JSON.stringify(rec.modules));

});

await journey('single-write', async () => {
// 单 agent（模块无外部工具）：内置 write 落在该 agent 私沙箱
name1 = 'e2e-single-' + Date.now();
const c1 = await api('POST', '/api/commands/create_session', {
  sandbox: HOST_SANDBOX,
  name: name1, kind: 'single',
  agents: [{ name: '专属', transient: true, modules: ['research'], model: 'm1' }],
});
assert(c1.status === 200, '建单 agent 工作', c1.text.slice(0, 200));
const meta1 = fs.readFileSync(path.join(sessionDir(name1), 'meta.yaml'), 'utf8');
assert(/kind: single/.test(meta1), 'meta.spec.kind = single', meta1.split('\n').slice(0, 6).join(' | '));

const said = await act(name1, 'send_message', { text: '记一笔' });
assert(said.status === 200, '单 agent 发言', said.text.slice(0, 200));
const note = path.join(dir(name1), '专属', 'mock-note.txt');
assert(fs.existsSync(note) && fs.readFileSync(note, 'utf8') === '来自内置工具', '内置 write 落在该 agent 私沙箱', note);

// 转录结构：一轮模型调用 = 一行，工具调用自成一条 tool 行
const l1 = await lines(name1);
assert(l1.map((x) => x.id).join() === '0,1,2', '一次工具循环 = 用户行 + 工具行 + 文本行（id 连续）', JSON.stringify(l1.map((x) => x.id)));
const t1 = (l1[1] || {}).tool || {};
assert(t1.name === 'write' && t1.ok === true && t1.module === '', '工具调用是一条 tool 行（内置工具 module 为空）', JSON.stringify(t1).slice(0, 200));
assert(l1[2] && !l1[2].tool, '最后一行是纯文本行', JSON.stringify(l1[2] || {}).slice(0, 160));

});

await journey('shell', async () => {
// 零模块 agent 的 shell：sandbox 只碰私有沙箱；成功与退出码两条都落成 tool 行。
// 容器围栏对 shell 是**严格**的（不允许降级）：安全模式（不写 ACL）下这条必然被拒，
// 所以只有真机围栏（--fence-live / CI 的 e2e job）才跑它，其余模式如实记一条 [探针]。
if (process.env.E2E_FENCE_LIVE !== '1') {
  console.log('[探针] 未开启真机围栏（--fence-live）：跳过容器 shell 场景（安全模式下严格围栏必然拒绝）');
} else {
  const nameShell = 'e2e-shell-' + Date.now();
  const cShell = await api('POST', '/api/commands/create_session', {
    sandbox: HOST_SANDBOX,
    name: nameShell, kind: 'single',
    agents: [{ name: '执行手', transient: true, modules: [], model: 'm1' }],
  });
  assert(cShell.status === 200, '建零模块单 agent 工作（shell）', cShell.text.slice(0, 200));
  const sShell = await act(nameShell, 'send_message', { text: '跑 shell' });
  assert(sShell.status === 200, '零模块 agent 跑 shell', sShell.text.slice(0, 200));
  const lShell = await lines(nameShell);
  const shells = lShell.map((x) => x.tool).filter((t) => t && t.name === 'shell');
  assert(shells.length === 2, '一次回复的两条 shell 调用都落成 tool 行', JSON.stringify(shells).slice(0, 300));
  assert(
    shells[0] && shells[0].ok === true && String(shells[0].output).includes('SHELL-OK-中文'),
    'sandbox shell 成功且中文原样回执',
    JSON.stringify(shells[0] || {}).slice(0, 300)
  );
  const exitNote = ((shells[1] || {}).notes || []).find((n) => n && n.code === 'shell.exit');
  assert(
    shells[1] && shells[1].ok === false && exitNote && String(exitNote.args && exitNote.args.code) === '7',
    '非零退出如实回执退出码',
    JSON.stringify(shells[1] || {}).slice(0, 300)
  );
  const shellCwd = pwdLine((shells[0] || {}).output);
  const shellPrivate = path.join(dir(nameShell), '执行手');
  assert(
    sameSandboxCwd(shellCwd, shellPrivate),
    'shell 回执的 cwd 是私有沙箱（宿主真实路径或视图写法，盘符按实例分配）',
    shellCwd + ' vs ' + shellPrivate + ' / ' + JSON.stringify(shells[0] || {}).slice(0, 800)
  );
  const shellFile = path.join(dir(nameShell), '执行手', 'shell-ok.txt');
  assert(
    fs.existsSync(shellFile) && fs.readFileSync(shellFile, 'utf8').includes('SHELL-OK-中文'),
    'shell 在 cwd 里写的文件，宿主能在真实私有沙箱读到（视图写法翻译正确）',
    shellFile + ' / ' + JSON.stringify(shells[0] || {}).slice(0, 1200)
  );

  /* 本机回环中继的端到端判据（缺口 container.loopback-relay-product-ports）：
     产品在听的端口报进 local_ports 必须被宿主侧拒绝，同一次调用的对照端口必须真通。
     判据在 crates/kernel/src/kernel/detail/container/relay.rs 的 open_conn（拒绝点在 dial 之前），
     单元侧已钉 served_by_product / same_executable，这里补的是「真产品实例 + 真会话」那一层。 */
  const productPort = Number(new URL(BASE).port);
  const controlPort = Number(new URL(MOCK_BASE).port);
  const nonce = 'relay-' + Date.now();
  const relayCap = await localRelayCapable();
  console.log('[中继] 本机能力面 net_local_ports = ' + relayCap + '（产品端口 ' + productPort + '）');
  const saidRelay = await act(nameShell, 'send_message', {
    text: '回环中继对照 产品=' + productPort + ' 中继=' + controlPort + ' 标记=' + nonce,
  });
  assert(saidRelay.status === 200, '回环中继场景发言', saidRelay.text.slice(0, 200));
  const relayRow = ((await lines(nameShell)).map((x) => x.tool).filter((t) => t && t.name === 'shell').pop()) || {};
  // ① 参数自证：两个端口确实报进了这次调用——否则"连不上"可能只是清单没生效（假绿）。
  const listedRaw = (relayRow.args || '').match(/"local_ports":\[([^\]]*)\]/);
  const listed = String((listedRaw && listedRaw[1]) || '')
    .split(',').map((s) => Number(s.trim())).filter((n) => n > 0);
  assert(
    listed.includes(productPort) && listed.includes(controlPort),
    '这次 shell 调用的 local_ports 带着产品端口与对照端口',
    JSON.stringify(listed) + ' vs ' + productPort + '/' + controlPort + ' :: ' + String(relayRow.args || '').slice(0, 300),
  );
  // 回执里两个端口各打一个单词结论：MARK / DATA / CLOSED / ERR（形状见 mock.js 的 relayProbe）。
  const outRelay = String(relayRow.output || '');
  const arm = (which) => (outRelay.match(new RegExp(which + '=(\\w+)')) || [])[1] || '';
  const productArm = arm('product');
  const controlArm = arm('control');
  // 把实际形状打进日志：MARK / DATA / CLOSED / ERR 各自含义见 mock.js 的 relayProbe（只看 PASS 分不出"没挂上"与"不给连"）。
  console.log('[中继] 本次签名 product=' + productArm + ' control=' + controlArm + ' ok=' + relayRow.ok);
  if (relayCap) {
    // ② 对照端口经中继真打到假供应商：证明中继活着、清单在放行该放行的——
    //    没有这一条，"产品端口连不上"可能只是中继根本没起来。
    assert(controlArm === 'MARK', '对照端口经容器内的 127.0.0.2 拿到应答（中继活着）', outRelay.slice(0, 400));
    const hits = await relayHits();
    assert(hits[nonce] === 1, '假供应商侧这次连接只被 accept 过一次', JSON.stringify(hits));
    // ③ 产品端口是宿主侧拒绝的签名：连上就被关（CLOSED）或连不上（ERR），绝不是应答。
    //    MARK / DATA 都等于产品端口被中继拨通了——控制面漏进容器，判失败。
    assert(
      relayRow.ok === true && (productArm === 'CLOSED' || productArm === 'ERR'),
      '产品在听的转录中心端口在容器内不可达（宿主侧 dial 之前就被拒）',
      'product=' + productArm + ' control=' + controlArm + ' :: ' + outRelay.slice(0, 400),
    );
  } else {
    // 本机落不出端口级中继（macOS 没有容器面，Linux 建不出 netns）：这次调用必须被**如实拒绝执行**，
    // 不降级成"回环全通"。判据在 crates/kernel/src/kernel/detail/confine/job.rs 按 local_relay() 决定拒绝还是执行。
    assert(
      relayRow.ok === false,
      '能力面未声明 net_local_ports 时，带 local_ports 的调用拒绝执行（fail-closed）',
      JSON.stringify(relayRow).slice(0, 400),
    );
  }
  // 沙箱内的独立 `solomni work` 经产品受控端点访问会话 work。
  const nameEp = 'e2e-work-endpoint-' + Date.now();
  const cEp = await api('POST', '/api/commands/create_session', {
    sandbox: HOST_SANDBOX,
    name: nameEp, kind: 'single',
    agents: [{ name: '端点手', transient: true, modules: [], model: 'm1' }],
  });
  assert(cEp.status === 200, '建零模块单 agent 工作（端点）', cEp.text.slice(0, 200));
  const sEp = await act(nameEp, 'send_message', { text: '受控端点' });
  assert(sEp.status === 200, '端点场景发言', sEp.text.slice(0, 200));
  const epRow = (await lines(nameEp)).map((x) => x.tool).filter((t) => t && t.name === 'shell').pop() || {};
  const epOut = String(epRow.output || '');
  assert(
    epRow.ok === true && epOut.includes('"local_head"') && !/work 端点不可用|参数错误|错误：/.test(epOut),
    '沙箱内 solomni work 经受控端点返回会话 work 状态',
    JSON.stringify(epRow).slice(0, 500),
  );
}

});

await journey('modules', async () => {
// 单 agent 带 2 个模块，且外部工具属于「第二个」模块：必须在它自己模块的目录里跑
fs.writeFileSync(path.join(ROOT, 'modules', 'toolbox', 'e2e.txt'), '第一行内容\n第二行内容\n');
const name1b = 'e2e-multi-' + Date.now();
const c1b = await api('POST', '/api/commands/create_session', {
  sandbox: HOST_SANDBOX,
  name: name1b, kind: 'single',
  agents: [{ name: '双子形', transient: true, modules: ['research', 'toolbox'], model: 'm1' }],
});
assert(c1b.status === 200, '建单 agent 工作（1 个 agent 带 2 个模块）', c1b.text.slice(0, 200));
const meta1b = fs.readFileSync(path.join(sessionDir(name1b), 'meta.yaml'), 'utf8');
assert((meta1b.match(/- research|- toolbox/g) || []).length >= 2, 'meta 记录了该 agent 的两个模块');
const said1b = await act(name1b, 'send_message', { text: '读一下' });
assert(said1b.status === 200, '多模块 agent 发言', said1b.text.slice(0, 200));
const lb = await lines(name1b);
const tb = (lb[1] || {}).tool || {};
assert(tb.module === 'toolbox' && tb.name === 'read_txt' && tb.ok === true, '外部工具用它自己模块的目录当 cwd 并成功（落成 tool 行）', JSON.stringify(tb).slice(0, 240));
assert(String(tb.output || '').includes('第二行内容'), '工具结果原文进了转录（重启后仍可回放）', String(tb.output).slice(0, 160));

// 多模块 agent 漏写 module 且裸名唯一：核心解析到唯一声明它的模块；同名歧义才拒绝（单测覆盖）。
const said1c = await act(name1b, 'send_message', { text: '不要写模块，直接读' });
assert(said1c.status === 200, '漏写 module 时仍能发言（不崩）', said1c.text.slice(0, 200));
const lc = await lines(name1b);
const done = lc.filter((x) => x.tool).pop() || {};
const ft = done.tool || {};
assert(ft.module === 'toolbox' && ft.name === 'read_txt' && ft.ok === true, '漏写 module 且裸名唯一 → 解析到唯一模块并成功', JSON.stringify(ft).slice(0, 240));

});

await journey('files', async () => {
// 上传（同名不覆盖）＋ 文件清单 ＋ @ 引用改写
const feed = Buffer.from('用户投喂');
const up1 = await upload(name1, 'f.txt', feed);
const up2 = await upload(name1, 'f.txt', feed);
assert(up1.status === 200 && up2.status === 200 && up2.json && up2.json.uploaded === false, '上传同名如实报出、不静默覆盖', up1.status + '/' + up2.status + ' ' + up2.text.slice(0, 120));
assert(fs.existsSync(path.join(wsDir(DEFAULT_WS), 'work', 'f.txt')), '投喂落在 work/');
const files = await api('GET', '/api/sessions/' + encodeURIComponent(name1) + '/files');
assert(files.status === 200 && (files.json.work || []).includes('f.txt'), 'GET /files 列出共享区文件', files.text.slice(0, 200));
const af = (files.json.agents || [])[0] || {};
assert((af.files || []).includes('mock-note.txt'), '/files 列出该 agent 沙箱里的成品', JSON.stringify(af).slice(0, 200));
const rr = files.json.roots || {};
assert(typeof rr.work === 'string' && /\/work$/.test(rr.work), '/files 返回共享区真实根（/ 分隔）', JSON.stringify(rr).slice(0, 220));
const ra = (rr.agents || [])[0] || {};
assert(String(ra.name || '') !== '' && String(ra.root || '').endsWith('/' + ra.name), '/files 返回 agent 沙箱真实根（与 agents 同序同名）', JSON.stringify(ra).slice(0, 220));
const saidRef = await act(name1, 'send_message', { text: '@work:f.txt 看一下' });
assert(saidRef.status === 200, '@ 引用发言', saidRef.text.slice(0, 200));
const lr = await lines(name1);
const ul = lr.filter((x) => x.speaker === '用户').pop() || {};
assert(!/@work:/.test(String(ul.line)) && /work[\\/]+f\.txt/.test(String(ul.line)), '核心把 @work:… 改写成真实绝对路径', String(ul.line).slice(0, 200));

// 句读标点不进路径：@work:f.txt，看一下 → work:/f.txt，看一下
const saidPunct = await act(name1, 'send_message', { text: '@work:f.txt，看一下' });
assert(saidPunct.status === 200, '带句读的引用发言', saidPunct.text.slice(0, 200));
const lp = await lines(name1);
const upl = lp.filter((x) => x.speaker === '用户').pop() || {};
assert(/work[\\/]+f\.txt，看一下/.test(String(upl.line)), '句读标点不入路径（留在正文里）', String(upl.line).slice(0, 200));

// 文件名含空格：引用用引号包住路径 → 仍能改写成正确路径
const spaced = '项目 说明.md';
const upSpace = await upload(name1, spaced, feed);
assert(upSpace.status === 200, '上传含空格文件名的文件', upSpace.text.slice(0, 160));
const saidSpace = await act(name1, 'send_message', { text: '@work:"' + spaced + '" 看一下' });
assert(saidSpace.status === 200, '引用含空格文件名', saidSpace.text.slice(0, 200));
const ls = await lines(name1);
const usl = ls.filter((x) => x.speaker === '用户').pop() || {};
assert(new RegExp('项目 说明\\.md').test(String(usl.line)) && !/@work:/.test(String(usl.line)), '引号内的空格路径被完整改写（真实路径）', String(usl.line).slice(0, 240));

});


await journey('bad-envelope', async () => {
// 非法工具信封：必须记成一条失败的工具行，且 JSON 绝不上屏（真实 bug 的回归）
const name1f = 'e2e-badenv-' + Date.now();
const c1f = await api('POST', '/api/commands/create_session', {
  sandbox: HOST_SANDBOX,
  name: name1f, kind: 'single',
  agents: [{ name: '坏信封手', transient: true, modules: ['toolbox'], model: 'm1' }],
});
assert(c1f.status === 200, '建「坏信封」工作', c1f.text.slice(0, 200));
const s1f = await act(name1f, 'send_message', { text: '坏信封' });
assert(s1f.status === 200, '非法信封发言', s1f.text.slice(0, 200));
const lf = await lines(name1f);
const tf = lf.filter((x) => x.tool).pop() || {};
assert(tf.tool && tf.tool.ok === false && tf.tool.name === 'write', '非法信封 → 一条 ok=false 的工具行（名字打捞为 write）', JSON.stringify(tf.tool || {}).slice(0, 200));
assert(lf.every((x) => !String(x.line || '').includes('"type"')), '非法信封的 JSON 没有上屏', JSON.stringify(lf.map((x) => String(x.line || '').slice(0, 40))));
assert(!fs.existsSync(path.join(dir(name1f), '坏信封手', 'a.md')), '非法信封没有被执行（沙箱里没有 a.md）');

});

await journey('unclosed-envelope', async () => {
// 正文在前、坏信封在后且未闭合：正文保留，坏 JSON 不上屏
const name1g = 'e2e-unclosed-' + Date.now();
const c1g = await api('POST', '/api/commands/create_session', {
  sandbox: HOST_SANDBOX,
  name: name1g, kind: 'single',
  agents: [{ name: '半截手', transient: true, modules: ['toolbox'], model: 'm1' }],
});
assert(c1g.status === 200, '建「半截信封」工作', c1g.text.slice(0, 200));
const s1g = await act(name1g, 'send_message', { text: '半截信封' });
assert(s1g.status === 200, '半截信封发言', s1g.text.slice(0, 200));
const lu = await lines(name1g);
const tu = lu.filter((x) => x.tool).pop() || {};
assert(tu.tool && tu.tool.ok === false && tu.tool.name === 'write', '未闭合信封也记成失败的工具行', JSON.stringify(tu.tool || {}).slice(0, 200));
assert(lu.some((x) => String(x.line || '').includes('好的。') && !String(x.line || '').includes('{')), '正文被保留下来（未闭合的坏 JSON 没有混进去）', JSON.stringify(lu.map((x) => String(x.line || '').slice(0, 40))));
assert(lu.every((x) => !String(x.line || '').includes('"type"')), '未闭合信封的 JSON 没有上屏', JSON.stringify(lu.map((x) => String(x.line || '').slice(0, 40))));

});

await journey('abs-path', async () => {
// 外部工具 + 真实绝对路径读用户投喂的文件（最初那个"read_txt 不认识路径"的场景，现在必须是绿的）
const name1h = 'e2e-abspath-' + Date.now();
const c1h = await api('POST', '/api/commands/create_session', {
  sandbox: HOST_SANDBOX,
  name: name1h, kind: 'single',
  agents: [{ name: '工具手', transient: true, modules: ['toolbox'], model: 'm1' }],
});
assert(c1h.status === 200, '建「绝对路径」工作', c1h.text.slice(0, 200));
const upH = await upload(name1h, 'g.txt', Buffer.from('绝对路径能读到'));
assert(upH.status === 200, '投喂 g.txt', upH.text.slice(0, 160));
const s1h = await act(name1h, 'send_message', { text: '绝对路径读一下' });
assert(s1h.status === 200, '绝对路径发言', s1h.text.slice(0, 200));
const lh = await lines(name1h);
const toolsH = lh.filter((x) => x.tool).map((x) => x.tool);
assert(toolsH[0] && toolsH[0].name === 'work_add' && toolsH[0].ok === true,
  '投喂的文件先经 work_add 检出进沙箱', JSON.stringify(toolsH[0] || {}).slice(0, 260));
const th = lh.filter((x) => x.tool).pop() || {};
assert(th.tool && th.tool.module === 'toolbox' && th.tool.name === 'read_txt' && th.tool.ok === true, '模块的外部工具用真实绝对路径读到了用户投喂的文件', JSON.stringify(th.tool || {}).slice(0, 260));
assert(String((th.tool || {}).output || '').includes('绝对路径能读到'), '工具真的读到了内容（cwd 与路径都对）', String((th.tool || {}).output).slice(0, 200));

});

await journey('patch', async () => {
// 自由格式补丁：信封 + 之后原样跟补丁正文（不转义）——这条新路径必须在真实二进制上通
const name1p = 'e2e-patch-' + Date.now();
const c1p = await api('POST', '/api/commands/create_session', {
  sandbox: HOST_SANDBOX,
  name: name1p, kind: 'single',
  agents: [{ name: '补丁手', transient: true, modules: ['research'], model: 'm1' }],
});
assert(c1p.status === 200, '建「补丁」工作', c1p.text.slice(0, 200));
const s1p = await act(name1p, 'send_message', { text: '打补丁' });
assert(s1p.status === 200, '补丁发言', s1p.text.slice(0, 200));
const lpatch = await lines(name1p);
const tpatch = lpatch.filter((x) => x.tool).pop() || {};
assert(tpatch.tool && tpatch.tool.name === 'patch' && tpatch.tool.ok === true, '自由格式补丁落成一条成功的工具行', JSON.stringify(tpatch.tool || {}).slice(0, 260));
const patched = path.join(dir(name1p), '补丁手', 'mock-patch.txt');
assert(fs.existsSync(patched), '补丁真的写下了文件');
assert(
  fs.readFileSync(patched, 'utf8') === '补丁第一行\n补丁第二行「引号、换行、冒号：都不用转义」',
  '补丁内容原样落盘（引号/换行/中文都没被转义）',
  JSON.stringify(fs.readFileSync(patched, 'utf8').slice(0, 200)),
);
assert(
  lpatch.every((x) => !String(x.line || '').includes('*** Add File') && !String(x.line || '').includes('补丁已经给出')),
  '补丁正文与它后面的散话都没有上屏（它是工具输入，不是发言）',
  JSON.stringify(lpatch.map((x) => String(x.line || '').slice(0, 40))),
);

});

await journey('ref-collab', async () => {
// 协作里引用某个 agent 的私沙：如实说明只有那个 agent 能读（speaker = None）
const name1e = 'e2e-refcollab-' + Date.now();
const c1e = await api('POST', '/api/commands/create_session', {
  sandbox: HOST_SANDBOX,
  name: name1e, kind: 'collab', task: '@sandbox:甲/秘密.md 只看这个',
  // 会议要够人数（讨论席两员）：第二个只是凑席，不参与这条断言。
  agents: [
    { name: '甲', transient: true, modules: ['summarizer'], model: 'm1' },
    { name: '乙', transient: true, modules: ['reviewer'], model: 'm1' },
  ],
});
assert(c1e.status === 200, '建引用私沙的协作工作', c1e.text.slice(0, 200));
const le = await lines(name1e);
const demand = le.filter((x) => x.speaker === '用户' && x.verb === '需求').pop() || {};
assert(String(demand.line).includes('秘密.md') && String(demand.line).includes('能读') && !/@sandbox:/.test(String(demand.line)), '协作里引用私沙 → 改写并如实说明只有该 agent 能读', String(demand.line).slice(0, 200));
assert(!String(demand.line).includes('）.md') && !String(demand.line).includes(') .md'), '改写后不残留路径尾巴（扩展名没被句读切断）', String(demand.line).slice(0, 200));

});

await journey('prose', async () => {
// 同一轮"先写正文再发工具信封"：正文进转录，信封 JSON 不出现在任何行里
const name1d = 'e2e-prose-' + Date.now();
const c1d = await api('POST', '/api/commands/create_session', {
  sandbox: HOST_SANDBOX,
  name: name1d, kind: 'single',
  agents: [{ name: '双子形2', transient: true, modules: ['research', 'toolbox'], model: 'm1' }],
});
assert(c1d.status === 200, '建「正文+工具」工作', c1d.text.slice(0, 200));
const sd = await act(name1d, 'send_message', { text: '顺便读一下' });
assert(sd.status === 200, '「正文+工具」发言', sd.text.slice(0, 200));
const ld = await lines(name1d);
assert(ld.map((x) => x.id).join() === '0,1,2,3', '正文行 + tool 行 + 答复行（4 条，id 连续）', JSON.stringify(ld.map((x) => x.id)));
assert(ld[1] && String(ld[1].line).includes('我先看一下这个文件。') && !String(ld[1].line).includes('{'), '工具轮的正文进了转录且不含 JSON', JSON.stringify(ld[1] || {}).slice(0, 200));
assert(ld[2] && ld[2].tool && ld[2].tool.name === 'read_txt', '正文之后紧跟工具卡片', JSON.stringify(ld[2] || {}).slice(0, 200));
assert(ld.every((x) => !String(x.line || '').includes('"type"')), '整条转录里没有信封 JSON', JSON.stringify(ld.map((x) => String(x.line || '').slice(0, 40))));

});

await journey('collab', async () => {
// 协作（非代拟）：两个 agent 跑完五阶段并交付
const name2 = 'e2e-collab-' + Date.now();
const c2 = await api('POST', '/api/commands/create_session', {
  sandbox: HOST_SANDBOX,
  name: name2, kind: 'collab', task: '一起把事情做完',
  agents: [
    { name: '甲', transient: true, modules: ['summarizer'], model: 'm1' },
    { name: '乙', transient: true, modules: ['reviewer'], model: 'm1' },
  ],
});
assert(c2.status === 200, '建协作工作（2 个 agent）', c2.text.slice(0, 200));
const begin = await answer(name2, 'begin_allow');
assert(begin.status === 200, '确认开始讨论', begin.text.slice(0, 200));
// 子会话的**事件台**要有它自己的权威行与运行态（不能只落在盘上）：否则打开它的标签页，
// 流式块永远等不到替换它的那一行——光标一直挂着、按钮永远停在「停止」（真机反馈过）。
const childBus = await api('GET', '/api/events?sid=' + encodeURIComponent(name2 + '--甲') + '&since=0');
const childJson = JSON.stringify((childBus.json && childBus.json.lines) || []);
assert(
  childJson.includes('"speaker":"甲"') && childJson.includes('"verb":"say"'),
  '子会话事件台带它自己的权威发言行（说话人与动词是结构化字段）',
  childJson.slice(0, 200)
);
assert(childJson.includes('"working"'), '子会话事件台带运行态（在跑/收尾）', childJson.slice(0, 200));
// 裁决卡上的**建议由核心 AI 给**（随 plan 那一次调用一起产出，不额外花调用）。
const stPlan = await stateOk();
const viewPlan = ((stPlan.json && stPlan.json.sessions) || []).find((v) => v.sid === name2);
const pendPlan = (viewPlan && viewPlan.pending) || null;
// 待裁决是**快照字段**（与推的 Decision 同源）：刷新页面照样画得出那张卡。
// 卡片里的"建议"由核心 AI 随 plan 那一次调用一起给（契约见单测 plan_review_carries_the_core_advice）。
// 卡片上那句"建议"**由核心 AI 给**（随 plan 那一次调用一起产出），快照里必须带上它。
assert(
  pendPlan && pendPlan.type === 'decision_card'
    && (pendPlan.options || []).some((o) => o.id === 'plan_start')
    && String((pendPlan.message || {}).detail || '').length > 0,
  '方案待审：快照里带核心 AI 的建议',
  JSON.stringify(pendPlan).slice(0, 260),
);
// 整理完停在**待审**：用户回一句明确的开工才推进；开工后节点在子会话里跑，交付是异步产生的。
await approvePlan(name2);
// 命令回包不再携带事实：协作的转录与交付从**落盘重放**取（快照）。
const ev2 = JSON.stringify(await waitForDelivery(name2));
// 用户回一句之后，**由核心 AI 判"明确了吗"**：明确才开工（这句是判定通过后核心说的话）。
assert(ev2.includes('照你说的开工'), '用户回应后由核心 AI 判定"明确"并开工', ev2.slice(-300));
assert(ev2.includes('甲') && ev2.includes('乙'), '协作转录以 agent 名为说话人', ev2.slice(0, 240));
assert(ev2.includes('delivery') || ev2.includes('交付'), '协作跑完并交付', ev2.slice(-240));
assert(fs.existsSync(path.join(dir(name2), '甲')) && fs.existsSync(path.join(dir(name2), '乙')), '两个 agent 各自沙箱目录已建');

});

await journey('delegate', async () => {
// 代拟：核心优先复用（单兵）+ 组装（新助手），确认后名单写回 meta
const name3 = 'e2e-delegate-' + Date.now();
// 协作且不给名单 = 委托核心代拟（delegate 由核心按形态派生，不再是参数）。
const c3 = await api('POST', '/api/commands/create_session', { sandbox: HOST_SANDBOX, name: name3, kind: 'collab', agents: [], task: '调研一下再总结' });
assert(c3.status === 200, '建代拟工作（无名单）', c3.text.slice(0, 200));
// 开场事实在**事件台**上（回包只给 head）：按会话过滤取它自己的流。
const c3Bus = JSON.stringify(
  ((await api('GET', '/api/events?sid=' + encodeURIComponent(name3) + '&since=0')).json || {}).lines || [],
);
assert(c3Bus.includes('代拟'), '核心已代拟名单', c3Bus.slice(0, 240));
const slate = await answer(name3, 'slate_confirm');
assert(slate.status === 200, '确认代拟名单', slate.text.slice(0, 200));
const meta3 = fs.readFileSync(path.join(sessionDir(name3), 'meta.yaml'), 'utf8');
assert(meta3.includes('单兵') && meta3.includes('新助手'), '名单写回 meta.yaml（复用项 + 组装项）', meta3.split('\n').slice(0, 20).join(' | '));
assert(/transient: false/.test(meta3), '复用项记为非常驻（transient: false）');
assert(/transient: true/.test(meta3), '组装项记为临时（transient: true）');
assert(fs.existsSync(path.join(dir(name3), '单兵')) && fs.existsSync(path.join(dir(name3), '新助手')), '确认名单后按 agent 名建出沙箱目录');
const begun3 = await answer(name3, 'begin_allow');
assert(begun3.status === 200, '代拟名单后开始讨论', begun3.text.slice(0, 200));
await approvePlan(name3);
const ev3 = JSON.stringify(await waitForDelivery(name3));
assert(ev3.includes('单兵'), '代拟出来的 agent 真的在发言', ev3.slice(0, 240));



/* ---------- 协作状态机的六条判据（L4） ----------
 * 现有用例只断言"跑完并交付"；这里把状态机的承诺逐条钉住：
 * agree 收敛 / leave 不可逆 / 轮次上限 / 返工闭环 / 撤回同意 / ask 中止。
 * 信封走向由 mock.js 按转录事实路由（夹具不改产品行为）。
 */

});

  await journey('collab-state-machine', async () => {
  // ① agree 收敛：只有一个人同意时不该收敛（要出现下一轮），两人都同意才收敛。
  const nA = 'e2e-collab-noconv-' + Date.now();
  assert((await api('POST', '/api/commands/create_session', {
    sandbox: HOST_SANDBOX,
    name: nA, kind: 'collab', task: '不收敛：先各说各的',
    agents: [
      { name: '甲', transient: true, modules: ['summarizer'], model: 'm1' },
      { name: '乙', transient: true, modules: ['reviewer'], model: 'm1' },
    ],
  })).status === 200, '建「不收敛」协作工作');
  assert((await answer(nA, 'begin_allow')).status === 200, '「不收敛」开始讨论');
  const tA = joined(await all(nA));
  assert(/\[轮次 2\]/.test(tA), '有人同意、有人没同意 → 不收敛，进入下一轮', tA.slice(-300));
  assert(!tA.includes('delivery'), '未收敛时不交付', tA.slice(-200));

  // ② leave 不可逆：退场后不再被询问；留下的那个人同意即收敛（退场者不算收敛门槛）。
  const nB = 'e2e-collab-leave-' + Date.now();
  assert((await api('POST', '/api/commands/create_session', {
    sandbox: HOST_SANDBOX,
    name: nB, kind: 'collab', task: '退场：甲先撤',
    agents: [
      { name: '甲', transient: true, modules: ['summarizer'], model: 'm1' },
      { name: '乙', transient: true, modules: ['reviewer'], model: 'm1' },
    ],
  })).status === 200, '建「退场」协作工作');
  assert((await answer(nB, 'begin_allow')).status === 200, '「退场」开始讨论');
  await approvePlan(nB);
  const tB = joined(await all(nB));
  const evB = JSON.stringify(await waitForDelivery(nB));
  assert(tB.includes('甲:leave'), '甲发了 leave', tB.slice(-300));
  // leave 之后不该再出现甲的发言：取 leave 之后那一段来断言。
  const afterLeave = tB.slice(tB.indexOf('甲:leave'));
  assert(!/\[甲:(say|agree|ask)/.test(afterLeave), 'leave 不可逆：退场之后甲不再发言', afterLeave.slice(0, 300));
  assert(evB.includes('delivery'), '退场者不算门槛：剩下的人同意即收敛并交付', evB.slice(-240));

  // ③ 轮次上限：谁都不同意 → 触上限并交用户裁决。
  const nC = 'e2e-collab-cap-' + Date.now();
  assert((await api('POST', '/api/commands/create_session', {
    sandbox: HOST_SANDBOX,
    name: nC, kind: 'collab', task: '上限：一直议下去',
    agents: [
      { name: '甲', transient: true, modules: ['summarizer'], model: 'm1' },
      { name: '乙', transient: true, modules: ['reviewer'], model: 'm1' },
    ],
  })).status === 200, '建「上限」协作工作');
  assert((await answer(nC, 'begin_allow')).status === 200, '「上限」开始讨论');
  const evC = JSON.stringify(await eventsOf(nC));
  assert(evC.includes('讨论轮次超限'), '触上限要如实说明并交用户裁决', evC.slice(-300));

  // ④ 返工闭环：验收先 fail → 定向返工 → 重验 → 交付。
  const nD = 'e2e-collab-rework-' + Date.now();
  assert((await api('POST', '/api/commands/create_session', {
    sandbox: HOST_SANDBOX,
    name: nD, kind: 'collab', task: '返工：第一次验收不过',
    agents: [
      { name: '甲', transient: true, modules: ['summarizer'], model: 'm1' },
      { name: '乙', transient: true, modules: ['reviewer'], model: 'm1' },
    ],
  })).status === 200, '建「返工」协作工作');
  assert((await answer(nD, 'begin_allow')).status === 200, '「返工」开始讨论');
  await approvePlan(nD);
  // 没过 = 暂停并**指名要返工的节点**（结构化字段），而不是整条链重来。
  // 总验收没过 → **指名要返工的节点**（结构化 rework 字段）→ 暂停等你定 → 点「继续」只重派它 → 重验交付。
  // 夹具按"这一次方案"记失败轮次（mock.js），所以首次必 fail、重派后必过。
  const evPause = await waitForDecision(nD, 'node_blocked');
  assert(
    evPause.includes('"nodes":["n1-1"]'),
    '总验收没过要指名要返工的节点 id（结构化字段，不是自由文本）',
    evPause.slice(-300),
  );
  assert(
    (await act(nD, 'control_session', { action: 'continue' })).status === 200,
    '点「继续」重派指名的节点',
  );
  const evD = JSON.stringify(await waitForDelivery(nD));
  assert(evD.includes('返工'), '验收 fail → 触发返工', evD.slice(-400));
  assert(evD.includes('delivery'), '返工后重验通过并交付', evD.slice(-240));

  // ⑤ 撤回同意：撤回行进转录，讨论重新打开并继续轮转。
  const nE = 'e2e-collab-withdraw-' + Date.now();
  assert((await api('POST', '/api/commands/create_session', {
    sandbox: HOST_SANDBOX,
    name: nE, kind: 'collab', task: '不收敛：撤回后重议',
    agents: [
      { name: '甲', transient: true, modules: ['summarizer'], model: 'm1' },
      { name: '乙', transient: true, modules: ['reviewer'], model: 'm1' },
    ],
  })).status === 200, '建「撤回」协作工作');
  assert((await answer(nE, 'begin_allow')).status === 200, '「撤回」开始讨论');
  const w = await act(nE, 'withdraw', { agent: '乙' });
  assert(w.status === 200, '撤回乙的同意', w.text.slice(0, 200));
  const wBus = JSON.stringify(
    ((await api('GET', '/api/events?sid=' + encodeURIComponent(nE) + '&since=0')).json || {}).lines || [],
  );
  assert(
    wBus.includes('"speaker":"用户"') && wBus.includes('"verb":"撤回"') && wBus.includes('"line":"乙"'),
    '撤回如实进转录（说话人/动词/正文都是结构化字段）',
    wBus.slice(0, 240)
  );

  // ⑥ ask 中止：agent 提问 → 轮转中止并呈给用户；回答后继续。
  const nF = 'e2e-collab-ask-' + Date.now();
  assert((await api('POST', '/api/commands/create_session', {
    sandbox: HOST_SANDBOX,
    name: nF, kind: 'collab', task: '提问：需要用户决定',
    agents: [
      { name: '甲', transient: true, modules: ['summarizer'], model: 'm1' },
      { name: '乙', transient: true, modules: ['reviewer'], model: 'm1' },
    ],
  })).status === 200, '建「提问」协作工作');
  // 不给 allow：授权自裁（yes,allow）会让 ask 留档不中止——这正是 allow 的语义分界，所以这里要验"不授权"那一侧。
  const beginF = await answer(nF, 'begin');
  assert(beginF.status === 200, '「提问」开始讨论（不授权自裁）', beginF.text.slice(0, 200));
  // 待裁决是**快照字段**（与推的 Decision 同源）：从 /api/state 的会话视图读。
  const stF = await stateOk();
  const viewF = ((stF.json && stF.json.sessions) || []).find((v) => v.sid === nF);
  const pendF = (viewF && viewF.pending) || null;
  assert(
    pendF && pendF.type === 'decision_card' && (pendF.options || []).some((o) => o.id === 'ask_reply'),
    'ask 中止轮转并把问题呈给用户（快照里带待裁决的卡）',
    JSON.stringify(pendF).slice(0, 300),
  );
  const ansF = await answer(nF, 'ask_reply', '用第一个方案');
  assert(ansF.status === 200, '回答 ask 后继续', ansF.text.slice(0, 200));
  const tF = joined(await all(nF));
  assert(tF.includes('用第一个方案'), '用户回答并入转录（进上下文）', tF.slice(-300));

  });

  await journey('mcp', async () => {
  /* ---------- MCP 常驻服务（L4）：模块声明的服务操作进模型工具面，经真进程被调用 ----------
   * 顺序是**产品约束**：单 agent 会话的工具面在建工作时装配一次，所以服务必须先启动、再建工作。
   * 夹具模块（mcp-toolbox）的命令由编排器按本机解释器名写入；服务本体就是仓库里的 tools/server.py。
   */
  {
    const MCP_MODULE = 'mcp-toolbox';
    const MCP_SERVICE = 'toolbox';
    const expectedSha = require('crypto').createHash('sha256').update('solomni').digest('hex');
    const mcpOpsWant = ['sha256', 'uuid', 'now', 'remember', 'recall'];
    assert((await reg('control_resident', { module: MCP_MODULE, name: MCP_SERVICE, action: 'enable' })).status === 200,
      '启用 MCP 常驻服务（声明 enabled=false，先经用户同意）');
    const mcpStart = await reg('control_resident', { module: MCP_MODULE, name: MCP_SERVICE, action: 'start' });
    const mcpOps = (mcpStart.json && mcpStart.json.operations) || [];
    assert(mcpStart.status === 200 && mcpOpsWant.every((o) => mcpOps.includes(o)),
      'MCP 服务拉起并发现操作（握手 + tools/list）', JSON.stringify(mcpOps));
    const nameM = 'e2e-mcp-' + Date.now();
    const cM = await api('POST', '/api/commands/create_session', {
      sandbox: HOST_SANDBOX,
      name: nameM, kind: 'single',
      agents: [{ name: '工具手', transient: true, modules: [MCP_MODULE], model: 'm1' }],
    });
    assert(cM.status === 200, '建「MCP 工具箱」工作（只有一个模块）', cM.text.slice(0, 200));
    const sM = await act(nameM, 'send_message', { text: 'MCP 工具箱：算摘要并把回执念回来' });
    assert(sM.status === 200, 'MCP 工作发言', sM.text.slice(0, 200));
    const rowsM = (await all(nameM)).filter((x) => x.tool).map((x) => x.tool);
    for (const r of rowsM) {
      console.log('   工具 ' + (r.module || '') + '.' + r.name + (r.ok ? ' 成功' : ' 失败') + ' → '
        + String(r.output || '').replace(/\s+/g, ' ').slice(0, 300));
    }
    const shaRow = rowsM.filter((r) => r.module === MCP_MODULE && r.name === 'toolbox.sha256').pop();
    assert(!!shaRow && shaRow.ok === true,
      '服务操作 toolbox.sha256 被调用并成功（经常驻服务路由）', JSON.stringify(shaRow || {}).slice(0, 300));
    assert(!!shaRow && String(shaRow.output).includes(expectedSha),
      '回执是服务真算出来的摘要（不是模型口述）', String((shaRow && shaRow.output) || ''));
    const saidM = (await all(nameM)).filter((x) => x.kind === 'msg').map((x) => String(x.line || '')).join('\n');
    assert(saidM.includes(expectedSha), '模型的发言带回了服务给的回执', saidM.slice(0, 300));
    assert((await reg('control_resident', { module: MCP_MODULE, name: MCP_SERVICE, action: 'stop' })).status === 200,
      '停止 MCP 服务');
  }


  });

  await journey('real-tools', async () => {
  /* ---------- 真工具链路（L4）：三个真模块三个语言，真的在真进程里跑 ----------
   * harvest（python）扫夹具共享区 → corpus.jsonl；render（node）把语料渲染成自包含 HTML；
   * indexer（C++，CI 里现编）建索引 → 检索有命中。
   * 这一段证明的是"三种语言的模块在真进程里真的能用"，与上面的信封/状态机验收互补。
   * 工具用真进程，所以路径必须是**提示词里给出的真实绝对路径**（相对路径会被围栏拒绝）。
   */
  const nameR = 'e2e-realtools-' + Date.now();
  const workDir = path.join(wsDir(DEFAULT_WS), 'work');
  const cR = await api('POST', '/api/commands/create_session', {
    sandbox: HOST_SANDBOX,
    name: nameR, kind: 'single',
    agents: [{ name: '资料手', transient: true, modules: ['harvest', 'render', 'indexer'], model: 'm1' }],
  });
  assert(cR.status === 200, '建「真工具」工作（harvest + render + indexer）', cR.text.slice(0, 200));
  // 投喂两份材料（走产品的上传入站面，落进本次工作的共享区）。
  assert((await upload(nameR, '甲.md', Buffer.from('# 甲\n\n本地优先的检索：索引建好之后可以离线查。\n', 'utf8'))).status === 200, '投喂甲.md');
  assert((await upload(nameR, '乙.md', Buffer.from('# 乙\n\n本地优先的检索：离线查更稳。\n', 'utf8'))).status === 200, '投喂乙.md');
  // 通用资产 fixture：1×1 PNG 与最小 MP4（ftyp 盒）走同一条上传 / 提交文件预览。
  const PNG_1X1 = PNG_1X1_BASE64;
  const MP4_FTYP = MP4_FTYP_HEX;
  assert((await upload(nameR, 'cover.png', Buffer.from(PNG_1X1, 'base64'))).status === 200, '投喂 cover.png（真实 PNG）');
  assert((await upload(nameR, 'clip.mp4', Buffer.from(MP4_FTYP, 'hex'))).status === 200, '投喂 clip.mp4（MP4 ftyp 盒）');
  const corpusPath = path.join(workDir, 'corpus.jsonl');
  const reportPath = path.join(workDir, 'report.html');
  const indexPath = path.join(workDir, 'index.bin');
  // 直接经产品入站面驱动一次发言：假供应商会按提示词分支发出 harvest.scan、render.report 与 indexer.build/query。
  const sayR = await act(nameR, 'send_message', { text: '真工具链路：先抽语料，再渲染报告，最后建索引并检索' });
  assert(sayR.status === 200, '「真工具」发言', sayR.text.slice(0, 200));
  const rowsR = (await all(nameR)).filter((x) => x.tool).map((x) => x.tool);
  // 失败时把工具原文打出来：真机围栏开着时（CI）只有它能说清是哪一层拦住了。
  for (const r of rowsR) {
    console.log('   工具 ' + (r.module || '') + '.' + r.name + (r.ok ? ' 成功' : ' 失败') + ' → '
      + String(r.output || '').replace(/\s+/g, ' ').slice(0, 1500));
  }
  // 图片 / 视频走同一套资产契约：提交历史与文件预览经动作面（work_log / work_show，与会话内工具同一份声明与回执）。
  const hist = await act(nameR, 'work_log', { limit: 20 });
  assert(hist.status === 200 && hist.json && hist.json.log && hist.json.log.head && hist.json.log.head.id != null,
    '读提交历史带 head', hist.text.slice(0, 200));
  for (const [file, media] of [['cover.png', 'image/png'], ['clip.mp4', 'video/mp4']]) {
    const v = await act(nameR, 'work_show', { commit: hist.json.log.head.id, path: file });
    const f = v.json && v.json.file;
    assert(v.status === 200 && f && f.media_type === media
      && typeof f.hash === 'string' && f.hash.length > 0
      && typeof f.size === 'number' && f.size > 0 && f.text == null,
      '提交文件预览对 ' + file + ' 给媒体类型 / 指纹 / 大小，不给文本', v.text.slice(0, 400));
  }
  // 产物走当前工具面：work_add 暂存 → work_commit 记进会话分支 → work_push 发布进共享区。
  const addRows = rowsR.filter((r) => r.name === 'work_add');
  assert(addRows.length === 2 && addRows.every((r) => r.ok === true),
    '资料与产物各经一次 work_add 暂存', JSON.stringify(addRows.map((r) => r.ok)));
  const commitRow = rowsR.filter((r) => r.name === 'work_commit').pop();
  assert(commitRow && commitRow.ok === true, 'work_commit 把产物记进会话分支', JSON.stringify(commitRow || {}).slice(0, 300));
  const pushRow = rowsR.filter((r) => r.name === 'work_push').pop();
  assert(pushRow && pushRow.ok === true, 'work_push 把产物发布进共享区', JSON.stringify(pushRow || {}).slice(0, 300));
  // 新版本工具同样经动作面：推送后分支与主线同头，status 干净、branch 范围净差异为零。
  const st = await act(nameR, 'work_status', {});
  assert(st.status === 200 && st.json && st.json.status && st.json.status.branch != null
    && st.json.status.ahead === 0 && st.json.status.behind === 0,
    'work_status：推送后分支与主线同头', st.text.slice(0, 300));
  const df = await act(nameR, 'work_diff', { scope: 'branch' });
  assert(df.status === 200 && df.json && df.json.diff && df.json.diff.total === 0,
    'work_diff：推送后分支对主线净差异为零', df.text.slice(0, 300));
  // 失败时要能一眼分清"目录不在"与"在但没权限"——两者的修法完全不同。
  console.log('   共享区存在吗：' + fs.existsSync(workDir) + '（' + workDir + '）');
  assert(rowsR.some((r) => r.name === 'scan'), 'harvest.scan 真的跑了（python 工具进程）', JSON.stringify(rowsR.map((r) => r.name)));
  assert(fs.existsSync(corpusPath), 'corpus.jsonl 真的落地', corpusPath);
  assert(rowsR.some((r) => r.name === 'report' && r.ok), 'render.report 真的跑了（node 工具进程）', JSON.stringify(rowsR.map((r) => [r.name, r.ok])));
  assert(fs.existsSync(reportPath), 'report.html 真的落地', reportPath);
  // 产物要真的来自语料：报告里得出现语料里的那两份资料（空对象兜底不算数）。
  const reportHtml = fs.readFileSync(reportPath, 'utf8');
  assert(/<html/i.test(reportHtml) && reportHtml.includes('甲.md') && reportHtml.includes('乙.md'),
    '报告是自包含 HTML 且按语料逐条列了目录', reportHtml.slice(0, 300));
  assert(rowsR.some((r) => r.name === 'build'), 'indexer.build 真的跑了（C++ 工具进程）', JSON.stringify(rowsR.map((r) => r.name)));
  assert(fs.existsSync(indexPath), 'index.bin 真的落地', indexPath);
  assert(rowsR.some((r) => r.name === 'query' && r.ok), 'indexer.query 真的跑了并成功', JSON.stringify(rowsR.map((r) => [r.name, r.ok])));
  // 检索结果里要有命中（不是空结果兜底）：语料里两份材料都含「检索」。
  const q = rowsR.filter((r) => r.name === 'query').pop();
  assert(q && /检索/.test(String(q.output || '')), 'query 有命中（不是空结果兜底）', String((q && q.output) || '').slice(0, 300));

  });

  await journey('run-module', async () => {
  // 不经 AI 直接跑模块（模块的独立入口 = 它声明的 tools）：同一份动作目录，**不建会话**。
  // 本机档按宿主目标装载运行包：pkgprobe 的 bin/ 进本次 PATH，直跑真的用上它。
  const pkgDirect = await reg('module.pkgprobe.echo', {});
  assert(pkgDirect.status === 200, '直跑本机运行包提供的工具（module.pkgprobe.echo）', pkgDirect.text.slice(0, 300));
  assert(
    pkgDirect.json && pkgDirect.json.ok === true && String(pkgDirect.json.output || '').includes('PKG-OK'),
    '运行包 bin/ 真的进了本次 PATH',
    JSON.stringify(pkgDirect.json).slice(0, 300),
  );
  const directRoot = path.join(ROOT, 'data', 'session', 'e2e-direct-' + Date.now());
  const directIn = path.join(directRoot, 'in');
  fs.mkdirSync(directIn, { recursive: true });
  fs.writeFileSync(path.join(directIn, '甲.md'), '# 甲\n\n不经 AI 直接跑模块。\n', 'utf8');
  const directOut = path.join(directRoot, 'corpus.jsonl');
  const direct = await reg('module.harvest.scan', { root: directIn, out: directOut, workspace: directRoot });
  assert(direct.status === 200, '不经 AI 直接跑模块工具（module.harvest.scan）', direct.text.slice(0, 300));
  assert(direct.json && direct.json.ok === true, '直跑的回执 ok=true', JSON.stringify(direct.json).slice(0, 300));
  assert(fs.existsSync(directOut), '直跑的产物落在用户指定目录', directOut);

  });

  await journey('native-tools', async () => {
  // 原生工具调用（真实二进制 + 真 HTTP）：先实测这条通道支持（探测把 tools 写回 native），
  // 再跑一次"一次回复两个调用"，并核对**发给供应商的历史就是协议形状**。
  // 放在最后：把 m1 判成 native 之后，前面那些信封场景的预期就不再成立。
  const probe = await reg('probe_model_tools', { id: 'm1' });
  assert(probe.status === 200 && probe.json && probe.json.outcome === 'supported', '探针判这条通道支持原生工具调用', probe.text.slice(0, 200));
  assert(probe.json && probe.json.mode === 'standard', '探测结论写回登记处（mode=standard）', JSON.stringify(probe.json));
  // 关流式：这条断言要看"最终那一条请求的消息形状"，非流式最好断言（流式分片的形状由 T2 契约测试盯）。
  assert((await reg('set_settings', { streaming: false })).status === 200, '关流式（本场景用）');
  const name1n = 'e2e-native-' + Date.now();
  const c1n = await api('POST', '/api/commands/create_session', {
    sandbox: HOST_SANDBOX,
    name: name1n, kind: 'single',
    agents: [{ name: '多调手', transient: true, modules: ['summarizer'], model: 'm1' }],
  });
  assert(c1n.status === 200, '建「原生多调用」工作', c1n.text.slice(0, 200));
  const s1n = await act(name1n, 'send_message', { text: '原生多调用' });
  assert(s1n.status === 200, '原生多调用发言', s1n.text.slice(0, 200));
  const ln = await lines(name1n);
  const toolsN = ln.filter((x) => x.tool);
  assert(toolsN.length === 2, '一次回复里的两个调用各成一条工具行', JSON.stringify(toolsN.map((x) => x.tool && x.tool.name)));
  assert(
    toolsN[0] && toolsN[0].tool.call_id === 'call_a' && toolsN[1] && toolsN[1].tool.call_id === 'call_b',
    '工具行记下供应商给的调用 id',
    JSON.stringify(toolsN.map((x) => x.tool && x.tool.call_id)),
  );
  assert(
    toolsN[0] && toolsN[1] && toolsN[0].tool.reply === toolsN[1].tool.reply,
    '同一次回复的工具行同号（一次回复原子落档）',
    JSON.stringify(toolsN.map((x) => x.tool && x.tool.reply)),
  );
  assert(toolsN.every((x) => x.tool.ok === true), '两个调用都真的执行了', JSON.stringify(toolsN.map((x) => x.tool && x.tool.ok)));
  assert(
    fs.existsSync(path.join(dir(name1n), '多调手', 'native-a.txt')) && fs.existsSync(path.join(dir(name1n), '多调手', 'native-b.txt')),
    '两个调用各写下一个文件（顺序内的两个都真的跑了）',
  );
  assert(ln.every((x) => !String(x.line || '').includes('"type"')), '原生通道的转录里没有信封 JSON', JSON.stringify(ln.map((x) => String(x.line || '').slice(0, 40))));
  const seen = await mockSeen();
  assert(
    seen && seen.assistantWithCalls === 1 && seen.toolMsgs === 2,
    '发回去的历史是协议形状（一条助手消息带 tool_calls + 两条 role=tool）',
    JSON.stringify(seen),
  );
  assert(seen && String(seen.toolIds) === 'call_a,call_b', '结果消息用 tool_call_id 各回应自己的调用', JSON.stringify(seen));
  assert((await reg('set_settings', { streaming: true })).status === 200, '恢复流式');


  });

  await journey('proxy', async () => {
  // ---- 代理模式（第三人形态）：核心代用户挑人 → 建子工作 → 转达 → 停止即全停 ----
  {
    await reg('upsert_agent', { name: '代甲', modules: ['render'], model: 'm1' });
    const pName = 'e2e-agency-' + Date.now();
    const created = await api('POST', '/api/commands/create_session', { sandbox: HOST_SANDBOX, name: pName, kind: 'proxy' });
    assert(created.status === 200 && created.json && created.json.sid === pName, '建代理会话（第三人形态，没有名单）', created.text.slice(0, 200));
    const said = await act(pName, 'send_message', { text: '把这件事做完' });
    assert(said.status === 200, '跟代理说一句，它自己跑一轮', said.text.slice(0, 200));
    const pl = await lines(pName);
    const proxyTools = pl.filter((x) => x.tool).map((x) => x.tool);
    // 失败时要能一眼看清代理每一步的真实回执（成功与否 + 原文），不只看名字。
    for (const t of proxyTools) {
      console.log('   代理工具 ' + t.name + (t.ok ? ' 成功' : ' 失败') + ' → '
        + String(t.output || '').replace(/\s+/g, ' ').slice(0, 800));
    }
    const called = proxyTools.map((t) => t.name);
    assert(called.indexOf('catalog_agents') >= 0, '代理先自己看清单（catalog_agents）', JSON.stringify(called));
    assert(called.indexOf('create_session') >= 0, '代理自己建出子工作（create_session）', JSON.stringify(called));
    assert(called.every((n) => ['catalog_agents', 'create_session'].indexOf(n) >= 0), '代理这一轮只用了它自己的工具面', JSON.stringify(called));
    const csRow = proxyTools.filter((t) => t.name === 'create_session').pop();
    assert(csRow && csRow.ok === true, '代理的 create_session 真的成功', JSON.stringify(csRow || {}).slice(0, 600));
    const st = await stateOk();
    const hist = (st.json && st.json.history) || [];
    const kid = hist.find((h) => h.parent === pName);
    assert(!!kid, '子工作挂在代理会话下（编排归属）', JSON.stringify(hist.map((h) => h.name + '<-' + (h.parent || ''))).slice(0, 800));
    if (kid) {
      const kr = await api('GET', '/api/history/' + encodeURIComponent(kid.name));
      assert(kr.text.indexOf('核心代理转达') >= 0, '子工作的记录里留下来源（核心的话不冒充用户原文）', kr.text.slice(0, 240));
      // 建会话 = 写开头 + 开工：task 已经是子会话的派发行，不用再发一条。
      assert(kr.text.indexOf('把这件事做完') >= 0, '开头的派发已经点火（create_session 自带 task）', kr.text.slice(0, 300));
    }
    const stopped = await act(pName, 'control_session', { action: 'stop' });
    assert(stopped.status === 200, '点停止', stopped.text.slice(0, 160));
    await new Promise((res) => setTimeout(res, 400));
    const st2 = await stateOk();
    const running = ((st2.json && st2.json.sessions) || []).filter((s) => s.running).map((s) => s.sid);
    assert(running.length === 0, '停止即全停：相关会话都不再跑', JSON.stringify(running));
  }
  });

  await journey('vm', async () => {
  // 虚拟机档真机会话（opt-in）：工具真在 guest 里跑，删会话后 guest 销毁。
  // 本段另含「外部工作区 + 虚拟机档」：会话树与外部根各挂一条稳定根（shell 读外部根被拒、声明
  //   fs.read: workspace 的工具读得到、写外部根被拒、写私沙落回宿主）。
  const vmLive = process.env.SOLOMNI_VM_LIVE === '1' || process.env.SOLOMNI_VM_QEMU;
  const hostWindows = process.platform === 'win32';
  // 虚拟根名不写死：取产品的值域（vm 策略 guest 参数的 values 就是 provision 清单里装齐的那些）。
  // 写死过一次名的代价：清单改名后这段在任何新机器上都起不来，而失败症状是"就绪检测不放行"。
  const vmGuest = process.env.SOLOMNI_VM_GUEST || (await vmGuestNames())[0] || '';
  if (!vmLive) {
    console.log('    [探针] 未开启虚拟机档会话验收：设 SOLOMNI_VM_LIVE=1、SOLOMNI_VM_QEMU 后重跑');
  } else if (!vmGuest) {
    console.log('    [探针] 本机没有装齐的虚拟根：先 solomni --provision --ensure --yes 补齐，或设 SOLOMNI_VM_GUEST 点名');
  } else {
    const nameVm = 'e2e-vm-' + Date.now();
    const cv = await api('POST', '/api/commands/create_session', {
      sandbox: HOST_SANDBOX,
      name: nameVm, kind: 'single',
      agents: [{ name: '探针兵', transient: true, modules: ['toolbox'], model: 'm1' }],
    });
    assert(cv.status === 200, '建虚拟机档工作（先本机档）', cv.text.slice(0, 200));
    const ev = await act(nameVm, 'edit_session', {
      agents: [{ name: '探针兵', modules: ['toolbox'], model: 'm1' }],
      sandbox: { policy: 'vm', params: { guest: vmGuest }, pins: {} },
    });
    assert(ev.status === 200, '改入虚拟机档（就绪检测放行）', ev.text.slice(0, 240));
    const saidVm = await act(nameVm, 'send_message', { text: '虚拟机档读一下' });
    assert(saidVm.status === 200, '虚拟机档发言', saidVm.text.slice(0, 200));
    const lv = await lines(nameVm);
    const tv = (lv.filter((x) => x.tool).pop() || {}).tool || {};
    assert(tv.module === 'toolbox' && tv.name === 'read_txt' && tv.ok === true, 'vm 档工具在 guest 里成功（落成 tool 行）', JSON.stringify(tv).slice(0, 300));
    assert(String(tv.output || '').includes('Debian GNU/Linux'), '工具读到的是 guest 的 os-release（不是宿主）', String(tv.output).slice(0, 240));

    const saidVmShell = await act(nameVm, 'send_message', { text: '虚拟机档 shell' });
    assert(saidVmShell.status === 200, '虚拟机档 shell 发言', saidVmShell.text.slice(0, 200));
    const lvs = await lines(nameVm);
    const shellVm = (lvs.filter((x) => x.tool).pop() || {}).tool || {};
    assert(
      shellVm.name === 'shell' && shellVm.ok === true && String(shellVm.output).includes('VM-SHELL-OK'),
      'vm 档 shell 在 guest 里成功',
      JSON.stringify(shellVm).slice(0, 300)
    );
    const vmShellFile = path.join(dir(nameVm), '探针兵', 'shell-guest.txt');
    assert(
      fs.existsSync(vmShellFile) && fs.readFileSync(vmShellFile, 'utf8').includes('VM-SHELL-OK'),
      'guest shell 的 cwd 是私有沙箱且写出来了',
      vmShellFile
    );

    const saidVmEp = await act(nameVm, 'send_message', { text: '虚拟机档端点' });
    assert(saidVmEp.status === 200, '虚拟机档端点发言', saidVmEp.text.slice(0, 200));
    const lve = await lines(nameVm);
    const epVm = (lve.filter((x) => x.tool).pop() || {}).tool || {};
    const epVmOut = String(epVm.output || '');
    assert(
      epVm.name === 'shell' && epVm.ok === true && epVmOut.includes('\"local_head\"') && !/work 端点不可用|参数错误|错误：/.test(epVmOut),
      'guest 内的 solomni work 经受控端点返回会话 work 状态',
      JSON.stringify(epVm).slice(0, 500)
    );

    // 共享后端的**实际形状**：各平台/变体跑一次要靠这条分辨，而不是靠"设了哪个环境变量"。
    // fstype 是 guest 内核记的事实：Windows 是 SMB 经 guestfwd 挂成 cifs；Linux 是 `mount -t virtiofs` / `mount -t 9p`。
    // 宿主配了什么不算——登记了 virtiofsd 就必须真挂上 virtiofs；要跑 9p 就得让本机**真拿不到** virtiofsd：
    // 登记为空不算没有，产品会兜底用项目内补齐的那份 `data/.vm/virtiofsd/virtiofsd`。静默回退不算通过。
    const wantShare = hostWindows ? 'cifs' : (process.env.SOLOMNI_VM_VIRTIOFSD ? 'virtiofs' : '9p');
    const diag = await diagnose(nameVm);
    const gotFs = (diag.mounts || []).map((m) => String(m.fstype || ''));
    console.log('    [虚拟机档] 本次共享档 = ' + wantShare + '（guest 挂载表：' + (gotFs.join(', ') || '(空)') + '）');
    assert(
      gotFs.includes(wantShare),
      'guest 实际挂上的是 ' + wantShare + ' 档（不是静默回退）：Windows 固定 SMB/cifs；Linux 9p 那趟要真的没有 virtiofsd（不在清单、不在 PATH），virtiofs 那趟要登记 SOLOMNI_VM_VIRTIOFSD',
      '挂载=' + gotFs.join(',') + ' 截断=' + (diag.truncated === true ? '是' : '否') + ' :: 诊断=' + lastDiag
    );

    // virtiofs 档：会话活着时守护进程要在跑（登记了 virtiofsd 才会选它，与组合根同一份判据）。
    if (process.env.SOLOMNI_VM_VIRTIOFSD) {
      const vfp = require('child_process').spawnSync('pgrep', ['-af', 'virtiofsd'], { encoding: 'utf8' });
      const vfAlive = (vfp.stdout || '').split('\n').filter((l) => l.includes('--socket-path') && l.includes('solomni-virtiofs-'));
      assert(vfAlive.length > 0, 'virtiofs 档下会话期 virtiofsd 要在跑', vfAlive.join(' | ').slice(0, 240));
    }
    // 诊断（真机）：让 guest 里留一个后台进程（工具本身立刻返回，核心空着），诊断要把它列出来。
    // 放在取消之前：按过停止的会话要先「继续」才接受派发。
    const saidBg = await act(nameVm, 'send_message', { text: '虚拟机档后台进程' });
    assert(saidBg.status === 200, '虚拟机档后台进程发言', saidBg.text.slice(0, 200));
    const bgRow = await waitToolRow(nameVm, 'shell', 60000);
    assert(!!bgRow, '后台进程那条工具行落盘', JSON.stringify(bgRow || {}).slice(0, 240));
    const bg = await waitGuestProcess(nameVm, /sleep 311/, 60000);
    assert(!!bg, 'guest 诊断列出 guest 里的后台进程', JSON.stringify(bg || []).slice(0, 300) + ' :: 诊断=' + lastDiag);
    assert(await waitRunning(nameVm, false, 60000), '后台进程那一段自己结束（工具不挂在后台进程上）');

    // 取消（真机）：一条要跑很久的 shell，跑着的时候按「停止」，guest 里不能留下这条进程。
    // 这条发言本身要等回合走到让出点才回包（工具跑 300 秒，远超 120 秒的请求上限），
    // 所以不 await：发出去就开始跑，下面靠运行态确认它真在跑，再按停止。
    act(nameVm, 'send_message', { text: '虚拟机档取消' }).catch((e) => {
      console.log('    [诊断] 取消发言的回包迟到：' + e.message);
    });
    const running = await waitRunning(nameVm, true, 60000);
    assert(running, '长命令让这一段真的在跑');
    const stop = await settle(act(nameVm, 'control_session', { action: 'stop' }), 30000, '跑着的时候按「停止」');
    assert(stop && stop.status === 200, '跑着的时候按「停止」', stop ? stop.text.slice(0, 240) : '限时内没有返回');
    if (stop) {
      assert(await waitRunning(nameVm, false, 60000), '停止之后这一段不再跑');
      const gone = await waitGuestProcess(nameVm, /sleep 300/, 30000, true);
      assert(gone, '取消后 guest 里没有残留的 sleep 进程');
    }

    // 删除会话：核心销毁该租约的 guest。
    const liveBeforeDelete = await liveProcs();
    assert(
      liveBeforeDelete.some((p) => p.purpose === 'guest'),
      '会话期 guest 进程在进程簿中存活',
      JSON.stringify(liveBeforeDelete).slice(0, 300),
    );
    if (hostWindows) {
      assert(
        liveBeforeDelete.some((p) => p.purpose === 'share:smb'),
        '会话期 SMB 共享守护进程在进程簿中存活',
        JSON.stringify(liveBeforeDelete).slice(0, 300),
      );
    }
    const del = await api('POST', '/api/history/' + encodeURIComponent(nameVm) + '/delete', {});
    assert(del.status === 200, '删除会话', del.text.slice(0, 200));
    assert(await waitDirGone(dir(nameVm), 30000), '删除会话后目录清掉', nameVm);
    const guestGone = await waitNoLiveProc((p) => p.purpose === 'guest', 60000);
    assert(
      guestGone,
      '删除会话后 guest 进程销毁（进程簿无存活条目）',
      JSON.stringify(await liveProcs()).slice(0, 300),
    );
    if (hostWindows) {
      const smbGone = await waitNoLiveProc((p) => p.purpose === 'share:smb', 60000);
      assert(
        smbGone,
        '删除会话后 SMB 共享守护进程销毁',
        JSON.stringify(await liveProcs()).slice(0, 300),
      );
    }
    if (process.env.SOLOMNI_VM_VIRTIOFSD) {
      const vfp = require('child_process').spawnSync('pgrep', ['-af', 'virtiofsd'], { encoding: 'utf8' });
      const vfAlive = (vfp.stdout || '').split('\n').filter((l) => l.includes('--socket-path') && l.includes('solomni-virtiofs-'));
      assert(vfAlive.length === 0, '删除会话后 virtiofsd 进程销毁', vfAlive.join(' | ').slice(0, 240));
    }
    // 虚拟机档 + 外部工作区（opt-in 真机）：会话树与外部根各挂一条稳定根；guest 内的可见面按**当次允许集**判——
    // 共享主副本不进 shell 的围栏，只有声明 fs.read: workspace 的工具调用读得到它（写一律被拒）。
    // 外部目录放 target/（仓库内、产品根 e2e/root 之外）：既是"产品根之外"，也不写系统临时目录。
    // 设了 SOLOMNI_UNC_ROOT 就跑第二遍，同一组断言换成 UNC 外部根（虚拟机档的 UNC 支持）；
    // UNC 根要是共享下的目录（共享根会被绑定层按真实原因拒）。
    // 每个外部根一个**不同**目录名：工作区 id 就是目录名，两个根同名会被当成同一个工作区。
    const extDirs = [path.resolve(__dirname, '..', '..', '..', 'target', 'e2e-ext-ws-' + process.pid + '-a')];
    const uncRoot = String(process.env.SOLOMNI_UNC_ROOT || '').trim();
    if (hostWindows && uncRoot) {
      const parts = uncRoot.replace(/^[\\/]{2}/, '').split(/[\\/]+/).filter(Boolean);
      assert(/^[\\/]{2}[^\\/]/.test(uncRoot), 'SOLOMNI_UNC_ROOT 必须是 UNC 路径（\\\\server\\share\\dir）', uncRoot);
      assert(parts.length >= 3, 'SOLOMNI_UNC_ROOT 必须指向共享下的具体目录（共享根会被绑定层拒绝）', uncRoot);
    }
    if (hostWindows && !uncRoot) {
      console.log('    [探针] 未设 SOLOMNI_UNC_ROOT：Windows UNC 外部根这一遍没有跑（收口验收要求设置并跑通）');
    }
    if (uncRoot) {
      extDirs.push(path.join(uncRoot, 'e2e-ext-ws-' + process.pid + '-b'));
    }
    for (const extDir of extDirs) {
      fs.rmSync(extDir, { recursive: true, force: true });
      fs.mkdirSync(extDir, { recursive: true });
      fs.writeFileSync(path.join(extDir, 'marker.txt'), 'VM-EXT-MARKER');
      const nameExt = 'e2e-vm-ext-' + Date.now();
      // 工作区是一等实体：先把外部根绑成一个工作区（id 就是目录名），再把会话开在它里面。
      const wsExt = path.basename(extDir);
      try {
        const cw = await api('POST', '/api/commands/create_workspace', { name: wsExt, root: extDir, confirm: true });
        assert(cw.status === 200, '建外部工作区（共享区绑外部目录）', cw.text.slice(0, 240));
        const ce = await api('POST', '/api/commands/create_session', {
          name: nameExt, kind: 'single', workspace: wsExt,
          // wsprobe 声明了 permissions.fs.read: [workspace]——它是 guest 内唯一能读到共享主副本的工具进程。
          agents: [{ name: '探针兵', transient: true, modules: ['wsprobe'], model: 'm1' }],
          sandbox: { policy: 'vm', params: { guest: vmGuest }, pins: {} },
          // 这条旅程不联网，档位用默认的离线即可。
          permission: 'offline',
        });
        assert(ce.status === 200, '在外部工作区里建虚拟机档会话', ce.text.slice(0, 240));
        if (ce.status === 200) {
          // 外部根的唯一真相是工作区记录（`workspace.yaml` 的 `root`），会话侧没有第二份投影
          // （判据见 `WorkspaceTop.root` 的约束）；所以这里读记录本身。
          const meta = path.join(wsDir(wsExt), 'workspace.yaml');
          assert(fs.existsSync(meta), '外部绑定写了工作区记录', meta);
          const bound = fs.existsSync(meta) ? yamlScalar(fs.readFileSync(meta, 'utf8'), 'root') : '';
          assert(bound && samePath(bound, extDir), '工作区记录的外部根指向那个目录', bound + ' vs ' + extDir);
          assert(!fs.existsSync(path.join(wsDir(wsExt), 'work')), '外部绑定不建工作区内 work/');
          const saidExt = await act(nameExt, 'send_message', { text: '虚拟机档外部工作区' });
          assert(saidExt.status === 200, '虚拟机档外部工作区发言', saidExt.text.slice(0, 200));
          const le = (await lines(nameExt)).filter((x) => x.tool).map((x) => x.tool);
          const shellExt = le.filter((t) => t.name === 'shell');
          const probeExt = le.filter((t) => t.module === 'wsprobe' && t.name === 'probe');
          assert(
            shellExt.length >= 2 && probeExt.length >= 2,
            '两趟 guest shell 与两趟 wsprobe 调用都落了工具行',
            JSON.stringify(le.map((t) => (t.module ? t.module + '.' : '') + t.name)),
          );
          // 失败现场要能分辨"不给读"与"没挂上"：receipt 的 output 是唯一的证人（带 errno 才分得开 EACCES 与 ENOENT）。
          const extEvidence = (t) => 'output=' + String((t || {}).output || '').replace(/\s+/g, ' ').slice(0, 400) + ' :: ' + JSON.stringify(t || {}).slice(0, 400);
          // ① 共享主副本不进 shell 的按次允许集：判据在 src/units/business/tools/domain/fence.rs 的 for_call
          //    与 src/tests/permission.rs 的 workspace_read_grant_follows_the_module_declaration，
          //    guest 内由 helper 的 Landlock 如实落实（docs/vm/README.md 的「稳定挂载根」）。
          const deniedWithEacces = (t) => {
            const out = String((t || {}).output || '');
            return /(?:^|\W)errno=13(?:\W|$)/.test(out) && /EACCES\b/.test(out);
          };
          assert(
            shellExt[0] && shellExt[0].ok === false && deniedWithEacces(shellExt[0]),
            'shell 读外部工作区被拒且回执带 EACCES（errno=13，不是没挂上的 ENOENT）：共享主副本不进 shell 的按次允许集',
            extEvidence(shellExt[0]),
          );
          // ② 外部根真挂进 guest 的正面证据：声明 fs.read: workspace 的那一次调用拿到只读授予，
          //    读得到宿主写下的 marker；没挂上会是 ENOENT，挂载或路径桥不对这里必红。
          assert(
            probeExt[0] && probeExt[0].ok === true && String(probeExt[0].output || '').includes('VM-EXT-MARKER'),
            'guest 里读到外部工作区的 marker（外部根已挂进 guest，且当次只读授予生效）',
            extEvidence(probeExt[0]),
          );
          // ③ 只读位：同一次调用给了读也没给写，宿主外部目录不能出现这个文件。
          assert(
            probeExt[1] && probeExt[1].ok === false && deniedWithEacces(probeExt[1]),
            '共享区在 guest 内只读：往外部根写被拒且回执带 EACCES（errno=13，只读位来自当次允许集，不是挂载只读或没挂上）',
            extEvidence(probeExt[1]),
          );
          assert(!fs.existsSync(path.join(extDir, 'deny.txt')), '被拒的写没有落到宿主外部目录');
          // ④ 私沙（会话树）可写：写回落回宿主。
          assert(shellExt[1] && shellExt[1].ok === true, 'guest shell 写私沙成功', JSON.stringify(shellExt[1] || {}).slice(0, 300));
          const privFile = path.join(treeDir(wsExt, nameExt), '探针兵', 'ext-priv.txt');
          assert(
            fs.existsSync(privFile) && fs.readFileSync(privFile, 'utf8').includes('VM-EXT-PRIV-OK'),
            'guest 写私沙落回会话树（宿主可见）',
            privFile,
          );
          const delExt = await api('POST', '/api/history/' + encodeURIComponent(nameExt) + '/delete', {});
          assert(delExt.status === 200, '删除外部工作区的虚拟机档会话', delExt.text.slice(0, 200));
          assert(await waitDirGone(treeDir(wsExt, nameExt), 30000), '删除会话后会话树目录清掉', nameExt);
          const extGone = await waitNoLiveProc((p) => p.purpose === 'guest' || p.purpose === 'share:smb', 60000);
          assert(
            extGone,
            '删除外部工作区会话后 guest 与共享守护进程销毁',
            JSON.stringify(await liveProcs()).slice(0, 300),
          );
          // 工作区是独立实体：删最后一个会话只撤树，空工作区留在清单里；删除工作区只走显式动作。
          assert(fs.existsSync(wsDir(wsExt)), '删最后一个会话不回收工作区（空工作区是合法状态）', wsExt);
          const dw = await reg('delete_workspace', { workspace: wsExt });
          assert(dw.status === 200, '显式删除工作区', dw.text.slice(0, 240));
          assert(!fs.existsSync(wsDir(wsExt)), '显式删工作区才回收目录', wsExt);
          assert(
            fs.existsSync(path.join(extDir, 'marker.txt')) && fs.readFileSync(path.join(extDir, 'marker.txt'), 'utf8').includes('VM-EXT-MARKER'),
            '删除会话不删外部目录',
          );
        }
      } finally {
        fs.rmSync(extDir, { recursive: true, force: true });
      }
    }
  }
  });

  await journey('parent-death', async () => {
  /* ---------- 父死子亡（L4）：核心被强杀，常驻服务进程必须跟着没 ----------
   * 前面 MCP 场景是**正常停止**服务；这里再起一次，让编排器把核心 SIGKILL 掉，
   * 按服务自己记下的 pid 断言它已消失。放在最后：核心一死，后面没有任何 HTTP 场景还能跑。
   * 覆盖率运行时跳过：SIGKILL 不跑 atexit，插桩进程的 profile 会整份丢掉；
   * 这条行为契约仍由普通 e2e 覆盖。
   */
  if (process.env.E2E_COVERAGE === '1') {
    console.log('SKIP 父死子亡（覆盖率运行：强杀会丢 profile；普通 e2e 仍覆盖）');
  } else {
    const MCP_MODULE = 'mcp-toolbox';
    const MCP_SERVICE = 'toolbox';
    const pidfile = path.join(ROOT, 'data', 'modules', 'mcp-toolbox', 'userdata', 'mcp-service.pid');
    fs.rmSync(pidfile, { force: true });
    const again = await reg('control_resident', { module: MCP_MODULE, name: MCP_SERVICE, action: 'start' });
    assert(again.status === 200, '为父死子亡场景再拉起 MCP 服务', again.text.slice(0, 300));
    const svcPid = await waitPidFile(pidfile, 10000);
    assert(svcPid > 0 && pidAlive(svcPid), '服务进程把自己的 pid 交出来了', String(svcPid));
    const corePid = Number(process.env.E2E_SRV_PID || 0);
    assert(corePid > 0, '编排器把核心 pid 交给了驱动', String(process.env.E2E_SRV_PID));
    if (svcPid > 0 && corePid > 0) {
      // 核心被**强杀**（不是正常退出）：守门进程与它拉起的服务都不该留下。
      try { process.kill(corePid, 'SIGKILL'); } catch (e) { assert(false, '强杀核心', e.message); }
      const gone = await waitPidGone(svcPid, 15000);
      assert(gone, '核心被强杀后，常驻服务进程跟着没了（父死子亡）', 'pid=' + svcPid);
    }
  }
  });

  console.log((failed ? 'E2E-FAILED failed=' + failed : 'E2E-DONE exitCode=0'));
  // 强制退出：fetch / 定时器 / 假供应商的 keep-alive 都可能把事件循环吊住；
  // 异常路径若不退出，编排器会一直等 driver，job 只能等 30 分钟超时。
  process.exitCode = failed ? 1 : 0;
  setTimeout(() => process.exit(failed ? 1 : 0), 250);
})().catch((e) => {
  console.log('FAIL 驱动异常 :: ' + e.message);
  if (e && e.cause) console.log('FAIL 驱动异常 cause :: ' + (e.cause.message || e.cause));
  if (e && e.stack) console.log(e.stack);
  process.exitCode = 1;
  setTimeout(() => process.exit(1), 250);
});
