/* 目的：模块与服务页：模块清单、安装信任、启停、服务进程、配置（工具调用不在这里）。
 * 管：该页的清单渲染、待信任确认与启停动作（经 /api/actions/{id}）、配置表单挂载。
 * 不管：设置中心分页框架（settings/hub.js）、弹层栈（ui/modal.js）、工具调用（features/actions/page.js）。
 * 联动：settings/hub.js 调用 modulesPage；config.js 渲染配置表单；本文件经 app 调用 actionUrl。
 */
import { moduleConfig } from './config.js';
let doc, state, api, ui, app;
let btn, emptyHint;
const $ = (sel) => doc.querySelector(sel);
/** 挂载：把本功能的入口登记到 app；跨功能调用一律经 app 晚绑定。 */
export function mount(root, deps) {
  ({ doc, state, api, ui, app } = deps);
  ({ btn, emptyHint } = ui);
  Object.assign(root, { modulesPage, renderModulesPanel, fire, panelSection });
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

/** 纯渲染（数据注入）：待信任的第三方模块 → 模块（状态 + 说明）→ 服务 → 用它的入口。 */
function renderModulesPanel(ctx, mods, services, reload, pending = []) {
  mods = mods || [];
  services = services || [];
  pending = pending || [];
  if (!mods.length && !pending.length) {
    ctx.body.appendChild(emptyHint('（modules/ 下没有模块）'));
    return;
  }
  for (const m of pending) renderPending(ctx, m, reload);
  for (const m of mods) {
    const sec = panelSection(m.id + (m.version ? ' ' + m.version : '') + (m.brief ? ' · ' + m.brief : ''));
    // 模块开关：停用会连带停掉它的常驻服务（核心侧级联）。
    const head = doc.createElement('div');
    head.className = 'svc-row';
    const state = doc.createElement('span');
    state.className = 'svc-state';
    state.textContent = m.enabled ? '整体启用' : '整体停用';
    head.appendChild(state);
    const toggle = btn(m.enabled ? '停用模块' : '启用模块', 'btn');
    toggle.onclick = () => fire(ctx, 'set_module_enabled', { module: m.id, enabled: !m.enabled }, reload);
    head.appendChild(toggle);
    sec.appendChild(head);

    // 来源：随包模块本来可信；第三方模块是用户确认这一版之后才进入可用清单。
    if (!m.bundled) {
      sec.appendChild(emptyHint('第三方模块（modules/' + m.id + '）：你确认了这一版；模块版本变化后需重新确认。'));
      const revoke = btn('撤销信任', 'btn');
      revoke.onclick = () => fire(ctx, 'untrust_module', { module: m.id }, reload);
      sec.appendChild(revoke);
    }
    // 安装页的披露：常驻服务不是会话子进程，跑起来就是宿主权限；声明了服务就要说清楚，不能等它在跑才显示。
    if ((m.services || []).length) {
      sec.appendChild(emptyHint('常驻服务以宿主权限运行（full-trust，不经会话围栏）。'));
    }
    // 权限声明（话术来自核心的 Permissions::brief）：超出基线的要求必须在启用前看见，空串表示没有额外要求。
    if (m.permissions_text) {
      sec.appendChild(emptyHint('权限声明：' + m.permissions_text + '。'));
    }

    // 服务：模块声明的常驻服务（声明在 modules[].services，运行态在 services）。
    sec.appendChild(ui.div('cfg-sec-title', '服务'));
    const declared = m.services || [];
    if (!declared.length) {
      sec.appendChild(emptyHint('（没有声明常驻服务）'));
    } else {
      for (const s of declared) {
        const rt = services.find((x) => x.module === m.id && x.name === s.name) || {};
        const row = doc.createElement('div');
        row.className = 'svc-row';
        const name = doc.createElement('span');
        name.className = 'svc-name';
        name.textContent = s.name + (rt.adapter ? ' · ' + rt.adapter : '') +
          ' · ' + (rt.state || (s.enabled ? '未启动' : '已禁用')) +
          (rt.sandbox === 'none' ? ' · 无沙箱（full-trust，宿主权限）' : '');
        row.appendChild(name);
        const sw = btn(s.enabled ? '停用服务' : '启用服务', 'btn');
        sw.onclick = () => fire(ctx, 'control_resident',
          { module: m.id, name: s.name, action: s.enabled ? 'disable' : 'enable' }, reload);
        row.appendChild(sw);
        sec.appendChild(row);
      }
    }

    // 配置：模块声明的表单；没有声明就不出现这一段。
    if (m.has_config) sec.appendChild(moduleConfig(m, { doc, api, ui, app }));

    // 调用是另一页的事：这里只说去哪儿，不把工具表单塞进启停设置里。
    sec.appendChild(ui.div('cfg-sec-title', '调用'));
    sec.appendChild(emptyHint('工具与服务的调用在「登记 → 动作与工具」：参数按声明现渲染，跑完的回执就在那里。'));
    ctx.body.appendChild(sec);
  }
}

/** 一张待信任卡片：说明来源、版本与能力，确认只绑这一版。 */
function renderPending(ctx, m, reload) {
  const sec = panelSection('待信任 · ' + m.id + (m.version ? ' ' + m.version : '') +
    (m.brief ? ' · ' + m.brief : ''));
  sec.appendChild(emptyHint('来源：' + (m.source || ('modules/' + m.id)) +
    '。信任只绑这一版；模块版本变化后需要重新确认。'));
  const caps = [];
  if (m.runtimes && m.runtimes.length) caps.push('运行能力：' + m.runtimes.join('、'));
  if (m.tools && m.tools.length) caps.push('工具：' + m.tools.join('、'));
  if (m.services && m.services.length) caps.push('服务：' + m.services.join('、') + '（以宿主权限运行，full-trust）');
  // 信任前最该看见的一条：模块自己声明要什么权限（宿主权限 / 读共享区 / 断网）。
  if (m.permissions_text) caps.push('权限：' + m.permissions_text);
  if (m.build && m.build.command) {
    caps.push('构建：' + m.build.command +
      (m.build.needs && m.build.needs.length ? '（需要 ' + m.build.needs.join('、') + '）' : '') +
      (m.build.net ? '，构建期联网' : ''));
  }
  if (caps.length) sec.appendChild(emptyHint(caps.join('\n')));
  if (m.system) sec.appendChild(emptyHint(m.system));
  const trust = btn('信任此版本', 'btn');
  trust.onclick = () => fire(ctx, 'trust_module', { module: m.id }, reload);
  sec.appendChild(trust);
  ctx.body.appendChild(sec);
}

/** 跑一条动作后再重绘面板：失败如实显示，成功按新状态重绘。 */
async function fire(ctx, id, args, reload) {
  try {
    await api('POST', app.actionUrl(id), args);
  } catch (e) {
    ctx.setMsg('操作失败：' + e.message, true);
    return;
  }
  await reload();
}

function panelSection(title) {
  const sec = doc.createElement('div');
  sec.className = 'svc-sec';
  const h = doc.createElement('div');
  h.className = 'svc-title';
  h.textContent = title;
  sec.appendChild(h);
  return sec;
}
