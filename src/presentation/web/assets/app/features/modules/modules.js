/* 目的：模块与服务页：一个模块一张卡片（启停 / 配置入口 / 服务子行），待信任卡片同形。
 * 管：该页的卡片渲染、待信任确认与启停动作（经 /api/commands/{id}）、打开配置弹层。
 * 不管：设置中心分页框架（settings/hub.js）、弹层栈（ui/modal.js）、配置表单本身（config.js）、
 *       工具调用（CLI 工具门）。
 * 联动：settings/hub.js 调用 modulesPage；config.js 的 openModuleConfig 打开配置弹层；copy.js 存长说明；
 *       本文件经 app 调用 commandUrl。 */
import { openModuleConfig } from './config.js';
import { modulesCopy } from './copy.js';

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
    try {
      if (app.refreshDomainState) await app.refreshDomainState();
    } catch (e) {
      c.setMsg('加载失败：' + e.message, true);
      return;
    }
    c.setMsg('');
    renderModulesPanel(c, state.modules || [], state.services || [], load, state.pending || [], state.modulesError, state.modulesVersion);
  };
  if (c.onModulesChange) c.onModulesChange(() => { load(); });
  load();
}

/** 纯渲染（数据注入）：待信任卡片 → 模块卡片；没有模块时一行空态。 */
function renderModulesPanel(ctx, mods, services, reload, pending = [], error = null, baseVersion = state.modulesVersion) {
  mods = mods || [];
  services = services || [];
  pending = pending || [];
  if (error) {
    ctx.body.appendChild(ui.callout({
      tone: 'error',
      title: '模块清单 / 状态文件错误',
      text: error + '（已保留最后一次可用数据；模块写动作已停用，请修复文件后重新读取）',
      actions: [{ label: '重新读取', cls: 'btn btn-primary', onClick: () => { reload(); } }],
    }));
  }
  if (!mods.length && !pending.length) {
    ctx.body.appendChild(emptyHint('（modules/ 下没有模块）'));
    return;
  }
  for (const m of pending) ctx.body.appendChild(pendingCard(ctx, m, reload, baseVersion, !!error));
  for (const m of mods) ctx.body.appendChild(moduleCard(ctx, m, services, reload, baseVersion, !!error));
}

/** 一张模块卡片：头行（名字 / 一句话 / 开关 / 配置）+ 弱化说明 + 服务子行。 */
function moduleCard(ctx, m, services, reload, baseVersion, errorBlocked) {
  const card = doc.createElement('div');
  card.className = 'mod-card';
  const { head, acts } = cardHead(m.id + (m.version ? ' ' + m.version : ''), m.brief);
  // 模块开关：停用会连带停掉它的常驻服务（核心侧级联）。
  acts.appendChild(switchButton({
    on: !!m.enabled,
    aria: (m.enabled ? '停用模块 ' : '启用模块 ') + m.id,
    disabled: !!errorBlocked,
    onToggle: () => { if (errorBlocked) return; fire(ctx, 'set_module_enabled', { module: m.id, enabled: !m.enabled, expected_version: baseVersion }, reload); },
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
    cfg.disabled = !!errorBlocked;
    cfg.onclick = () => openModuleConfig(m, { doc, api, ui, app, state });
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
    revoke.disabled = !!errorBlocked;
    revoke.onclick = () => { if (!errorBlocked) fire(ctx, 'untrust_module', { module: m.id, expected_version: baseVersion }, reload); };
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
        : rt.sandbox === 'fenced' ? ' · 围栏运行（fenced）' : '') +
      (rt.approval ? ' · ' + rt.approval : '') +
      (rt.refresh_problem ? ' · 刷新验证失败' : '');
    row.appendChild(name);
    // 操作定义查看 / 确认入口：完整定义与差异按需读取（/api/residents/{模块}/{服务}），不塞进状态快照。
    const def = btn('操作定义', 'link-btn');
    def.onclick = () => openServiceDetail({ module: m.id, name: s.name }, { doc, api, ui, app, reload });
    row.appendChild(def);
    row.appendChild(switchButton({
      on: !!s.enabled,
      small: true,
      aria: (s.enabled ? '停用服务 ' : '启用服务 ') + s.name,
      disabled: !!errorBlocked,
      onToggle: () => {
        if (errorBlocked) return;
        fire(ctx, 'control_resident',
          { module: m.id, name: s.name, action: s.enabled ? 'disable' : 'enable', expected_version: baseVersion }, reload);
      },
    }));
    list.appendChild(row);
  }
  card.appendChild(list);
  return card;
}

/** 常驻服务操作定义弹层：完整定义 / 差异 / 批准状态；确认新定义或保留旧清单（人经动作面确认）。
 * 说明：已建立会话保留创建时的操作说明快照；批准只改变可用性，新说明在新建或重建会话后生效。 */
function openServiceDetail(svc, deps) {
  const { doc, api, ui, app, reload } = deps;
  ui.openModalLayer('操作定义 · ' + svc.module + '.' + svc.name, (c) => {
    const box = doc.createElement('div');
    box.className = 'mod-svc-detail';
    c.body.appendChild(box);
    const actions = doc.createElement('div');
    actions.className = 'form-actions';
    const status = doc.createElement('span');
    status.className = 'cfg-hint mod-cfg-status';
    const close = ui.btn('关闭', 'btn');
    close.onclick = c.close;
    const keep = ui.btn('保留旧清单', 'btn');
    const approve = ui.btn('确认新定义', 'btn btn-primary');
    actions.appendChild(status);
    actions.appendChild(keep);
    actions.appendChild(approve);
    actions.appendChild(close);
    c.foot.appendChild(actions);

    const opText = (rec) => {
      const op = (rec && rec.operation) || {};
      const params = op.parameters === null || op.parameters === undefined
        ? '（未声明）' : JSON.stringify(op.parameters);
      return '• ' + (op.name || '') + '  [' + String((rec && rec.digest) || '').slice(0, 12) + ']\n' +
        '  说明：' + (op.description || '（空）') + '\n  参数：' + params;
    };
    const changeText = (ch) => {
      const before = ch.before && ch.before.operation ? ch.before.operation : null;
      const after = ch.after && ch.after.operation ? ch.after.operation : null;
      const lines = ['• ' + ch.kind + ' ' + ch.name];
      if (before) lines.push('  旧：' + (before.description || '（空）'));
      if (after) lines.push('  新：' + (after.description || '（空）'));
      if (ch.parameters_changed) lines.push('  参数变了（完整参数见上方定义）');
      return lines.join('\n');
    };

    async function load() {
      box.innerHTML = '';
      box.appendChild(ui.emptyHint('加载中…'));
      let detail = null;
      try {
        const data = await api('GET', '/api/residents/' + encodeURIComponent(svc.module) + '/' + encodeURIComponent(svc.name));
        detail = data.service || {};
      } catch (e) {
        box.innerHTML = '';
        box.appendChild(ui.callout({ tone: 'error', title: '读取操作定义失败', text: e.message }));
        return;
      }
      box.innerHTML = '';
      box.appendChild(ui.div('mod-card-note',
        '状态：' + (detail.state || '') + ' · 批准：' + (detail.approval || '') +
        (detail.reason ? ' · ' + detail.reason : '')));
      if (detail.refresh_problem) {
        box.appendChild(ui.callout({
          tone: 'warn',
          title: '操作定义刷新验证失败，该服务的调用已冻结',
          text: detail.refresh_problem,
        }));
      }
      box.appendChild(ui.div('mod-card-note',
        modulesCopy.serviceDefinitionNote.detail));
      const section = (title, text) => {
        box.appendChild(ui.div('cfg-sec-title', title));
        box.appendChild(ui.el('pre', 'mod-svc-pre', text));
      };
      if ((detail.changes || []).length) {
        section('差异（' + detail.changes.length + '）', detail.changes.map(changeText).join('\n'));
      }
      section('已批准基线（' + (detail.approved || []).length + '）',
        (detail.approved || []).length ? detail.approved.map(opText).join('\n') : '（还没有确认过基线）');
      if ((detail.discovered || []).length) {
        section('当前发现（' + detail.discovered.length + '）', detail.discovered.map(opText).join('\n'));
      } else if ((detail.declared || []).length) {
        section('静态声明（' + detail.declared.length + '）', detail.declared.map((op) =>
          '• ' + op.name + '\n  说明：' + (op.description || '（空）') + '\n  参数：' +
          (op.parameters === null || op.parameters === undefined ? '（未声明）' : JSON.stringify(op.parameters))
        ).join('\n'));
      }
      if ((detail.rejected || []).length) {
        section('已保留旧清单的候选', detail.rejected.join('\n'));
      }
      const running = detail.state === '运行中';
      const frozen = !!detail.refresh_problem;
      keep.classList.toggle('hidden', !(detail.approval_code === 'pending' || detail.approval_code === 'unconfirmed') || frozen);
      approve.classList.toggle('hidden', !running || frozen || detail.approval_code === 'confirmed');
      approve.onclick = async () => {
        status.textContent = '确认中…';
        try {
          await c.mutate('control_resident', { module: svc.module, name: svc.name, action: 'approve' });
          if (c.syncResidentsBaseline) c.syncResidentsBaseline();
          status.textContent = '已确认当前操作定义';
          if (reload) await reload();
          await load();
        } catch (e) {
          status.textContent = '操作失败：' + e.message;
        }
      };
      keep.onclick = async () => {
        status.textContent = '保存中…';
        try {
          await c.mutate('control_resident', { module: svc.module, name: svc.name, action: 'keep_old' });
          if (c.syncResidentsBaseline) c.syncResidentsBaseline();
          status.textContent = '已保留旧清单';
          if (reload) await reload();
          await load();
        } catch (e) {
          status.textContent = '操作失败：' + e.message;
        }
      };
    }
    load();
  });
}

/** 一张待信任卡片：同一卡片外形 + 警示描边；说明来源、版本与能力，确认只绑这一版。 */
function pendingCard(ctx, m, reload, baseVersion, errorBlocked) {
  const card = doc.createElement('div');
  card.className = 'mod-card is-warn';
  const { head, acts } = cardHead('待信任 · ' + m.id + (m.version ? ' ' + m.version : ''), m.brief);
  const trust = btn('信任此版本', 'btn btn-primary');
  trust.disabled = !!errorBlocked;
  trust.onclick = () => { if (!errorBlocked) fire(ctx, 'trust_module', { module: m.id, expected_version: baseVersion }, reload); };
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
  b.disabled = !!o.disabled;
  b.onclick = o.onToggle;
  return b;
}

/** 跑一条动作后再重绘面板：失败如实显示，成功按新状态重绘。 */
async function fire(ctx, id, args, reload) {
  try {
    if (ctx.mutate) await ctx.mutate(id, args);
    else await api('POST', app.commandUrl(id), args);
  } catch (e) {
    ctx.setMsg('操作失败：' + e.message, true);
    return;
  }
  await reload();
}
