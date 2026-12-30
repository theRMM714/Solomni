/* 目的：模块与服务页：一个模块一张卡片（启停 / 配置入口 / 服务子行），待信任卡片同形。
 * 管：该页的卡片渲染、待信任确认与启停动作（经 /api/commands/{id}）、打开配置弹层。
 * 不管：设置中心分页框架（settings/hub.js）、弹层栈（ui/modal.js）、配置表单本身（config.js）、
 *       工具调用（CLI 工具门）。
 * 联动：settings/hub.js 调用 modulesPage；config.js 的 openModuleConfig 打开配置弹层；
 *       本文件经 app 调用 commandUrl。 */
import { openModuleConfig } from './config.js';

let doc, state, api, ui, app;
let btn, emptyHint, chipGroup;

/** 挂载：把本功能的入口登记到 app；跨功能调用一律经 app 晚绑定。 */
export function mount(root, deps) {
  ({ doc, state, api, ui, app } = deps);
  ({ btn, emptyHint, chipGroup } = ui);
  Object.assign(root, { modulesPage, renderModulesPanel, fire });
}

function modulesPage(c) {
  const load = async () => {
    c.body.innerHTML = '';
    c.setMsg('加载中…');
    let mods = [];
    let services = [];
    let pending = [];
    try {
      const st = await api('GET', '/api/state');
      mods = st.modules || [];
      services = st.services || [];
      pending = st.pending || [];
    } catch (e) {
      c.setMsg('加载失败：' + e.message, true);
      return;
    }
    c.setMsg('');
    renderModulesPanel(c, mods, services, load, pending);
  };
  load();
}

/** 纯渲染（数据注入）：待信任卡片 → 模块卡片；没有模块时一行空态。 */
function renderModulesPanel(ctx, mods, services, reload, pending = []) {
  mods = mods || [];
  services = services || [];
  pending = pending || [];
  if (!mods.length && !pending.length) {
    ctx.body.appendChild(emptyHint('（modules/ 下没有模块）'));
    return;
  }
  for (const m of pending) ctx.body.appendChild(pendingCard(ctx, m, reload));
  for (const m of mods) ctx.body.appendChild(moduleCard(ctx, m, services, reload));
}

/** 一张模块卡片：头行（名字 / 一句话 / 开关 / 配置）+ 弱化说明 + 服务子行。 */
function moduleCard(ctx, m, services, reload) {
  const card = doc.createElement('div');
  card.className = 'mod-card';
  const { head, acts } = cardHead(m.id + (m.version ? ' ' + m.version : ''), m.brief);
  // 模块开关：停用会连带停掉它的常驻服务（核心侧级联）。
  acts.appendChild(switchButton({
    on: !!m.enabled,
    aria: (m.enabled ? '停用模块 ' : '启用模块 ') + m.id,
    onToggle: () => fire(ctx, 'set_module_enabled', { module: m.id, enabled: !m.enabled }, reload),
  }));
  if (m.has_config) {
    // 有配置声明才出现；带文字的按钮比一个齿轮更容易发现。
    const cfg = doc.createElement('button');
    cfg.type = 'button'; cfg.className = 'btn mod-cfg-btn';
    cfg.setAttribute('aria-label', '配置 ' + m.id);
    if (cfg.dataset) cfg.dataset.tip = '配置 ' + m.id;
    cfg.appendChild(ui.icon('gear'));
    const cfgText = doc.createElement('span'); cfgText.textContent = '配置';
    cfg.appendChild(cfgText);
    cfg.onclick = () => openModuleConfig(m, { doc, api, ui, app });
    acts.appendChild(cfg);
  }
  card.appendChild(head);

  // 信任 / 权限 / full-trust 都是弱化小字，不再各占一块。
  const meta = doc.createElement('div');
  meta.className = 'mod-card-meta';
  // 来源：随包模块本来可信；第三方模块是用户确认这一版之后才进入可用清单。
  if (!m.bundled) {
    const note = noteLine('第三方模块（modules/' + m.id + '）· 你确认了这一版；版本变化后需重新确认');
    // 撤销信任是这条说明的唯一动作，挂在同一行尾。
    const revoke = btn('撤销信任', 'link-btn');
    revoke.onclick = () => fire(ctx, 'untrust_module', { module: m.id }, reload);
    note.appendChild(revoke);
    meta.appendChild(note);
  }
  // 安装页的披露：按清单真实档位说明常驻服务的运行方式（缺省围栏；显式 run: full 才是宿主权限）。
  if ((m.services || []).length) {
    const full = !!(m.permissions && m.permissions.run === 'full');
    meta.appendChild(noteLine(full
      ? '常驻服务以宿主权限运行（run: full，不经围栏）'
      : '常驻服务在围栏中运行（模块目录只读、私有区可写、默认断网）'));
  }
  // 权限声明（话术来自核心的 Permissions::brief）：超出基线的要求在启用前看见。
  if (m.permissions_text) meta.appendChild(noteLine('权限声明：' + m.permissions_text));
  if (meta.children.length) card.appendChild(meta);

  // 服务：模块声明的常驻服务（声明在 modules[].services，运行态在 services）；没有就整段不出现。
  const declared = m.services || [];
  if (!declared.length) return card;
  card.appendChild(ui.div('mod-card-sub', '服务'));
  const list = doc.createElement('div');
  list.className = 'mod-svc-list';
  for (const s of declared) {
    const rt = services.find((x) => x.module === m.id && x.name === s.name) || {};
    const row = doc.createElement('div');
    row.className = 'mod-svc-row';
    const name = doc.createElement('span');
    name.className = 'mod-svc-name';
    name.textContent = s.name + (rt.adapter ? ' · ' + rt.adapter : '') +
      ' · ' + (rt.state || (s.enabled ? '未启动' : '已禁用')) +
      (rt.sandbox === 'none' ? ' · 无沙箱（full-trust，宿主权限）'
        : rt.sandbox === 'fenced' ? ' · 围栏运行（fenced）' : '');
    row.appendChild(name);
    row.appendChild(switchButton({
      on: !!s.enabled,
      small: true,
      aria: (s.enabled ? '停用服务 ' : '启用服务 ') + s.name,
      onToggle: () => fire(ctx, 'control_resident',
        { module: m.id, name: s.name, action: s.enabled ? 'disable' : 'enable' }, reload),
    }));
    list.appendChild(row);
  }
  card.appendChild(list);
  return card;
}

/** 一张待信任卡片：同一卡片外形 + 警示描边；说明来源、版本与能力，确认只绑这一版。 */
function pendingCard(ctx, m, reload) {
  const card = doc.createElement('div');
  card.className = 'mod-card is-warn';
  const { head, acts } = cardHead('待信任 · ' + m.id + (m.version ? ' ' + m.version : ''), m.brief);
  const trust = btn('信任此版本', 'btn btn-primary');
  trust.onclick = () => fire(ctx, 'trust_module', { module: m.id }, reload);
  acts.appendChild(trust);
  card.appendChild(head);

  const meta = doc.createElement('div');
  meta.className = 'mod-card-meta';
  meta.appendChild(noteLine('来源：' + (m.source || ('modules/' + m.id)) + '。信任只绑这一版；版本变化后需重新确认'));
  if (m.runtimes && m.runtimes.length) meta.appendChild(chipGroup(m.runtimes, { label: '运行能力', max: 6 }));
  if (m.tools && m.tools.length) meta.appendChild(chipGroup(m.tools, { label: '工具', max: 6 }));
  if (m.services && m.services.length) meta.appendChild(chipGroup(m.services, { label: '服务', max: 6 }));
  const caps = [];
  if (m.services && m.services.length) {
    const full = !!(m.permissions && m.permissions.run === 'full');
    caps.push(full
      ? '服务以宿主权限运行（run: full，不经围栏）'
      : '服务在围栏中运行（模块目录只读、私有区可写、默认断网）');
  }
  // 信任前最该看见的一条：模块自己声明要什么权限（宿主权限 / 读共享区 / 断网）。
  if (m.permissions_text) caps.push('权限：' + m.permissions_text);
  if (m.build && m.build.command) {
    caps.push('构建：' + m.build.command +
      (m.build.needs && m.build.needs.length ? '（需要 ' + m.build.needs.join('、') + '）' : '') +
      (m.build.net ? '，构建期联网' : ''));
  }
  for (const text of caps) meta.appendChild(noteLine(text));
  if (m.system) meta.appendChild(noteLine(m.system));
  card.appendChild(meta);
  return card;
}

/** 卡片头：左边名字 + 一句话，右边动作区（开关 / 配置 / 信任）。 */
function cardHead(titleText, briefText) {
  const head = doc.createElement('div');
  head.className = 'mod-card-head';
  const main = doc.createElement('div');
  main.className = 'mod-card-main';
  const title = doc.createElement('div');
  title.className = 'mod-card-title';
  title.textContent = titleText;
  main.appendChild(title);
  if (briefText) main.appendChild(ui.div('mod-card-brief', briefText));
  const acts = doc.createElement('div');
  acts.className = 'mod-card-acts';
  head.appendChild(main);
  head.appendChild(acts);
  return { head, acts };
}

function noteLine(text) {
  return ui.div('mod-card-note', text);
}

/** 左右滑动开关：真按钮 + role=switch，轨道与圆钮都用 CSS 画；小号只留轨道（服务子行用）。 */
function switchButton(o) {
  const b = doc.createElement('button');
  b.type = 'button';
  b.className = 'mod-switch' + (o.on ? ' is-on' : '') + (o.small ? ' is-sm' : '');
  b.setAttribute('role', 'switch');
  b.setAttribute('aria-checked', o.on ? 'true' : 'false');
  b.setAttribute('aria-label', o.aria);
  if (b.dataset) b.dataset.tip = o.aria;
  const track = doc.createElement('span');
  track.className = 'mod-switch-track';
  const knob = doc.createElement('span');
  knob.className = 'mod-switch-knob';
  track.appendChild(knob);
  b.appendChild(track);
  b.onclick = o.onToggle;
  return b;
}

/** 跑一条动作后再重绘面板：失败如实显示，成功按新状态重绘。 */
async function fire(ctx, id, args, reload) {
  try {
    await api('POST', app.commandUrl(id), args);
  } catch (e) {
    ctx.setMsg('操作失败：' + e.message, true);
    return;
  }
  await reload();
}
