/* 目的：设置中心里「生成与上下文」「沙箱围栏」「资源与进程」三页的控件。
 * 管：这四页的表单字段与说明文案，读写设置值。
 * 不管：提交与保存（见 pages.js 的 settingsForm / saveSettings）、分页框架（hub.js）。
 * 联动：pages.js 的 settingsForm 逐页调用。
 */
import { settingsCopy } from './copy.js';

let doc, api, ui, state;
let field;
/** 挂载：把本功能的入口登记到 app；跨功能调用一律经 app 晚绑定。 */
export function mount(root, deps) {
  ({ doc, api, ui, state } = deps);
  ({ field } = ui);
  Object.assign(root, { buildGeneratePage, buildSandboxPage, buildResourcesPage });
}
/// 分区标题：把一页的字段分成可扫的几组，组间画一条细线。
function secTitle(text) {
  const h = doc.createElement('div');
  h.className = 'form-sec-title';
  h.textContent = text;
  return h;
}

/// 1 页：生成与上下文。
function buildGeneratePage(c, f) {
  c.body.appendChild(secTitle('输出'));
  c.body.appendChild(f.stream.wrap);
  c.body.appendChild(f.cot.wrap);
  c.body.appendChild(field('思考等级', f.thinkLevels.node, settingsCopy.thinkingLevels));
  c.body.appendChild(secTitle('上下文与压缩'));
  c.body.appendChild(ui.attachHelp(f.to.wrap, settingsCopy.firstResponseTimeout));
  c.body.appendChild(ui.attachHelp(f.remind.wrap, settingsCopy.remindCap));
  c.body.appendChild(ui.attachHelp(f.pct.wrap, settingsCopy.compactAt));
  c.body.appendChild(ui.attachHelp(f.keep.wrap, settingsCopy.compactKeep));
  c.body.appendChild(field('压缩用模型', f.compactModel, settingsCopy.compactModel));
  c.body.appendChild(ui.attachHelp(f.promptHistory.wrap, settingsCopy.promptHistory));
}

/// 2 页：沙箱围栏。策略在创建会话时选（本机围栏 / 无沙箱 / 客机），这里只剩机器级授权。
function buildSandboxPage(c, f) {
  c.body.appendChild(ui.detail(settingsCopy.sandboxHard));
  c.body.appendChild(secTitle('Windows 容器'));
  c.body.appendChild(f.writeAcl.wrap);
  c.body.appendChild(ui.detail(settingsCopy.windowsAcl));
}

/// 外部工具现状：一行一件——登记值 / 项目内那份 / 这次用哪份 / 能不能用（后端同一个解析器算出来）。
function toolStatusBox() {
  const box = doc.createElement('div');
  box.className = 'cfg-log tool-status';
  const rows = state.vm_tools || [];
  if (!rows.length) { box.textContent = '读不到外部工具现状（后端未给出）。'; return box; }
  const word = { ok: '可用', path: '仅在 PATH 上', missing: '不可用' };
  const from = { registered: '设置登记', provisioned: '项目内补齐', path: 'PATH' };
  box.textContent = rows.map((t) => {
    const parts = [t.label + '：' + (word[t.state] || t.state)];
    if (t.using) parts.push('使用 ' + t.using);
    if (t.source) parts.push('来源 ' + (from[t.source] || t.source));
    if (t.provisioned && t.source !== 'provisioned') parts.push('项目内已补齐 ' + t.provisioned);
    if (!t.registered && !t.provisioned) parts.push('未登记、项目内也没补');
    return parts.join(' · ');
  }).join('\n');
  return box;
}

/// 并发准入现状：三条闸的计数、峰值、拒绝数，以及最近几条拒绝。
function admissionStatus() {
  const box = doc.createElement('div');
  box.className = 'cfg-log';
  const a = state.admission;
  if (!a) { box.textContent = '读不到准入状态（后端未给出）。'; return box; }
  const line = (g) => g.resource + '：在跑 ' + g.active +
    (g.queued ? '（排队 ' + g.queued + '）' : '') +
    ' · 峰值 ' + g.peak + ' · 拒绝 ' + g.refused;
  const why = { 'queue-full': '队满', timeout: '超时', 'owner-budget': 'owner 预算', cancelled: '取消', 'loopback-full': '回环满' };
  const rows = [line(a.outbound), line(a.processes), line(a.loopback)];
  const recent = (a.recent || []).slice(-3).map((e) =>
    e.resource + ' · ' + e.owner + ' · ' + (why[e.reason] || e.reason));
  if (recent.length) rows.push('最近拒绝：' + recent.join('；'));
  box.textContent = rows.join('\n');
  return box;
}

/// 4 页：资源与进程。
function buildResourcesPage(c, f) {
  c.body.appendChild(secTitle('虚拟机'));
  c.body.appendChild(ui.attachHelp(f.guests.wrap, settingsCopy.guestLimits));
  c.body.appendChild(secTitle('并发准入'));
  c.body.appendChild(ui.detail(settingsCopy.ioLimits));
  c.body.appendChild(f.outbound.wrap);
  c.body.appendChild(f.outboundBg.wrap);
  c.body.appendChild(f.processes.wrap);
  c.body.appendChild(f.perOwner.wrap);
  c.body.appendChild(f.loopback.wrap);
  c.body.appendChild(admissionStatus());
  c.body.appendChild(secTitle('外部工具'));
  c.body.appendChild(f.qemuPath.wrap);
  c.body.appendChild(f.virtiofsdPath.wrap);
  c.body.appendChild(f.smbdPath.wrap);
  c.body.appendChild(toolStatusBox());
  c.body.appendChild(secTitle('进程'));
  const title = doc.createElement('div');
  title.className = 'wf-label';
  title.textContent = '现在在跑什么';
  const box = doc.createElement('div');
  box.className = 'cfg-log';
  box.textContent = '读取中…';
  c.body.appendChild(title);
  c.body.appendChild(box);
  api('GET', '/api/processes').then((r) => {
    const list = (r && r.procs) || [];
    box.textContent = list.length ? list.map((p) =>
      (p.alive ? '在跑' : '已退出（等对账清）') + ' · ' + p.purpose + ' · ' + p.owner + ' · pid ' + p.pid +
      (p.orphanRisk ? ' · 父死子亡未挂上（核心被强杀会留下）：' + (p.guardNote || '') : '')
    ).join('\n') : '没有产品起的长驻进程。';
  }).catch((e) => { box.textContent = '读不到：' + e.message; });
}