/* 目的：顶部状态栏——上下文用量、思考档、网络档位与共享区卡片入口。
 * 管：syncStatusbar / openPermissionMenu / openThinkingMenu / switchThinking / switchPermission。
 * 不管：不改会话内容；档位切换走统一动作分发。
 * 联动：档位目录来自 app/stores/settings.js；工作卡来自 app 上的 loadWork / openShellCard。 */

import { PERMISSION_LABELS, PERMISSION_ORDER, hasNetworkTier, thinkingLabel } from '../../stores/settings.js';
import { ctxChipClass, shellAbnormal, shellRunning, shellSecs, statusPrintOf } from './print.js';
import { fmtDuration, fmtTokens, timeAgo } from '../../core/format.js';

let g, doc, state, api, ui, app;
let icon;
const commandUrl = (...a) => app.commandUrl(...a);
const openConfig = (...a) => app.openConfig(...a);
const openContextCard = (...a) => app.openContextCard(...a);
const openShellCard = (...a) => app.openShellCard(...a);
const openToolsMenu = (...a) => app.openToolsMenu(...a);
const openWorkCard = (...a) => app.openWorkCard(...a);
const paintShellCard = (...a) => app.paintShellCard(...a);
const paintContextCard = (...a) => app.paintContextCard(...a);
const refreshState = (...a) => app.refreshState(...a);

/// 选择器简写：模块内的 DOM 查找一律走注入的 doc。
const $ = (sel) => doc.querySelector(sel);

/* 网络档位小卡片：只列两档 + 一个“更多设置”。子会话禁用比父档更宽的选项；
 * 生成中禁用全部（后端也会拒绝，这里先给出原因，免得白点一下）。 */
function openPermissionMenu(chip, s) {
  const current = s.permission_profile || 'offline';
  const parent = s.permission_parent || null;
  const parentIdx = parent ? PERMISSION_ORDER.indexOf(parent) : PERMISSION_ORDER.length - 1;
  /** @type {Array<{label?: string, icon?: string, disabled?: boolean, reason?: string, sep?: boolean, danger?: boolean, onClick?: () => void}>} */
  const items = [];
  items.push(...PERMISSION_ORDER.map((id, i) => {
    const disabled = s.running || (!!parent && i > parentIdx);
    const reason = s.running
      ? '会话正在生成：先停止再切网络档位'
      : (!!parent && i > parentIdx ? '子会话只能收窄：要放宽请改主会话' : '');
    return {
      icon: id === current ? 'check' : 'shield',
      label: PERMISSION_LABELS[id] + (id === current ? '（当前）' : ''),
      disabled,
      reason,
      onClick: () => { if (id !== current) switchPermission(s.sid, id); },
    };
  }));
  if (!s.auto) {
    items.push({ sep: true });
    items.push({ icon: 'gear', label: '更多会话设置…', onClick: () => openConfig(s.sid) });
  }
  ui.menu(chip, items);
}

/* 思考强度小卡片：工作根一个档；只列后端给的已映射档，没选过档时直接勾共同默认档。 */
function openThinkingMenu(chip, s) {
  const th = s.thinking || { level: null, default_level: null, label: '未设置', options: [], note: '' };
  const current = th.level || th.default_level || '';
  const items = [];
  // 没有统一默认档时（各模型默认不同 / 都没设默认），保留一个跟随默认的状态项。
  if (!th.default_level) {
    items.push({
      icon: !th.level ? 'check' : 'dot',
      label: '跟随默认' + (!th.level ? '（当前）' : ''),
      disabled: !!s.running,
      reason: s.running ? '会话正在生成：先停止再切换思考强度' : '',
      onClick: () => { if (th.level) switchThinking(s.sid, ''); },
    });
  }
  for (const o of (th.options || [])) {
    const isCurrent = current === o.id;
    items.push({
      icon: isCurrent ? 'check' : 'dot',
      label: o.label + (isCurrent ? '（当前）' : ''),
      disabled: !!s.running,
      reason: s.running ? '会话正在生成：先停止再切换思考强度' : '',
      onClick: () => {
        if (isCurrent) return;
        switchThinking(s.sid, o.id === th.default_level ? '' : o.id);
      },
    });
  }
  ui.menu(chip, items);
}

/* 切换思考强度：只写工作根 meta，下一次生成生效；后端拒绝时原样显示原因。 */
async function switchThinking(sid, level) {
  const s = state.sessions.get(sid);
  if (!s) return;
  if (s.running) { ui.toast('warn', '会话正在生成：先停止再切换思考强度'); return; }
  try {
    await api('POST', commandUrl('set_thinking'), { session_id: sid, level });
    await refreshState();
    ui.toast('ok', '思考强度：' + (level ? thinkingLabel(level) : '跟随模型默认'));
  } catch (e) {
    ui.toast('err', e.message || String(e));
  }
}

/* 快速切档只改网络档位；共享区范围原样保留，要改这些走“更多会话设置”。 */
async function switchPermission(sid, profile) {
  const s = state.sessions.get(sid);
  if (!s) return;
  if (s.running) { ui.toast('warn', '会话正在生成：先停止再切网络档位'); return; }
  try {
    await api('POST', commandUrl('set_permission_profile'), { session_id: sid, profile });
    await refreshState();
    ui.toast('ok', '网络档位：' + (PERMISSION_LABELS[profile] || profile));
  } catch (e) {
    ui.toast('err', e.message || String(e));
  }
}

/* 状态栏横向滚动：内容超出 760px 列时给左右按钮、鼠标拖拽，触屏走原生滑动。
 * 按钮只在对应方向还有内容时出现，滚到两端就收起来。 */
let statusScroll = { inner: null, prev: null, next: null };

function statusScrollBtn(dir, label, inner, sign) {
  const b = doc.createElement('button');
  b.type = 'button';
  b.className = 'status-scroll-btn ' + dir;
  b.setAttribute('aria-label', label);
  b.appendChild(ui.icon('chevron-right'));
  b.onclick = () => {
    const view = doc.defaultView;
    const reduce = !!(view && view.matchMedia && view.matchMedia('(prefers-reduced-motion: reduce)').matches);
    inner.scrollBy({
      left: sign * Math.max(160, Math.round(inner.clientWidth * 0.6)),
      behavior: reduce ? 'auto' : 'smooth',
    });
  };
  return b;
}

function updateStatusScroll() {
  const { inner, prev, next } = statusScroll;
  if (!inner || !prev || !next) return;
  const max = inner.scrollWidth - inner.clientWidth;
  const can = inner.clientWidth > 0 && max > 1;
  prev.hidden = !can || inner.scrollLeft <= 1;
  next.hidden = !can || inner.scrollLeft >= max - 1;
}

/* 鼠标拖拽滚动；拖过 4px 就把这次 click 吞掉，避免拖动后误开 chip 的菜单。 */
function bindStatusDrag(inner) {
  let down = false, moved = false, captured = false, startX = 0, startLeft = 0;
  inner.addEventListener('pointerdown', (e) => {
    if (e.pointerType === 'touch' || e.button !== 0) return;
    down = true; moved = false; captured = false;
    startX = e.clientX; startLeft = inner.scrollLeft;
  });
  inner.addEventListener('pointermove', (e) => {
    if (!down) return;
    const dx = e.clientX - startX;
    if (!moved && Math.abs(dx) < 4) return;
    if (!moved) {
      // 只有真的开始拖才捕获指针并进入拖拽态：按下就 capture 会把 chip 的 click
      // 重定向到这个容器，点卡片就再也收不到事件了。
      moved = true;
      captured = true;
      inner.classList.add('dragging');
      if (inner.setPointerCapture) inner.setPointerCapture(e.pointerId);
    }
    inner.scrollLeft = startLeft - dx;
    e.preventDefault();
  });
  const end = (e) => {
    if (!down) return;
    down = false;
    inner.classList.remove('dragging');
    if (captured && inner.releasePointerCapture && e.pointerId != null) {
      try { inner.releasePointerCapture(e.pointerId); } catch (err) { /* 指针已失效 */ }
    }
    captured = false;
  };
  inner.addEventListener('pointerup', end);
  inner.addEventListener('pointercancel', end);
  inner.addEventListener('click', (e) => {
    if (!moved) return;
    e.stopPropagation();
    e.preventDefault();
    moved = false;
  }, true);
  inner.addEventListener('scroll', updateStatusScroll, { passive: true });
  inner.addEventListener('keydown', (e) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    e.preventDefault();
    inner.scrollBy({ left: (e.key === 'ArrowLeft' ? -1 : 1) * 160, behavior: 'smooth' });
  });
}

/* 状态栏 DOM 视图：同一会话的刷新只原地更新槽位内容（不换节点、不 innerHTML=''），
 * 切会话才整栏重建；槽位集合变化就地增删。横向 scrollLeft 由同一个 inner 保留。
 * 视图缓存放在模块里而不是会话对象上（切走再切回不能拿旧 print 跳过绘制）。 */
let statusView = null; // { sid, bar, inner, prev, next, chips, print, kinds }

function slotKinds(s) {
  const kinds = [];
  if (s.permission_label && hasNetworkTier(s.sandbox_capabilities)) kinds.push('permission');
  if (s.thinking) kinds.push('thinking');
  if (s.shell) kinds.push('shell');
  if (!s.flows) kinds.push('context');
  kinds.push('tools');
  kinds.push('work');
  return kinds;
}

function chipTextNode(chip) {
  return Array.from(chip.children || []).find((c) => String(c.className).split(' ').includes('status-chip-text')) || null;
}

/// 一个 chip 槽位的当前展示事实（文案 / tip / 配色）；只为当前会话计算，建节点与原地更新共用。
function chipView(kind, s) {
  if (kind === 'permission') {
    return {
      icon: 'shield', label: '网络档位',
      text: s.permission_label + (s.permission_narrowed ? '（收窄）' : ''),
      tip: '当前网络档位：' + s.permission_label + '（点开可切换；子会话只能收窄）',
      cls: '',
    };
  }
  if (kind === 'thinking') {
    const th = s.thinking;
    return {
      icon: 'cpu', label: '思考强度',
      text: '思考 ' + (th.label || '未设置'),
      tip: th.note ? th.note : '当前思考强度：' + (th.label || '未设置') + '（点开可切换；子会话与工作根共享）',
      cls: th.note ? 'warn' : '',
    };
  }
  if (kind === 'shell') {
    const sh = s.shell;
    const running = shellRunning(sh);
    const dur = fmtDuration(shellSecs(sh));
    // 历史回放没有墙钟时间：耗时只取回执里的「耗时」行，没留下就不写。
    const hist = sh.historical ? '（历史）' : '';
    const since = sh.historical && sh.elapsed_secs == null ? '' : ' · ' + dur;
    const abnormal = shellAbnormal(sh);
    let text;
    if (running) text = 'shell 运行中 · ' + dur;
    else if (abnormal) text = 'shell ' + abnormal + hist + since;
    else if (sh.historical) {
      const code = sh.exit_code == null ? (sh.ok ? '完成' : '中止') : '退出码 ' + sh.exit_code;
      text = 'shell ' + code + hist + since;
    } else if (sh.exit_code == null) text = 'shell ' + (sh.ok ? '完成' : '中止') + since;
    else text = 'shell 退出码 ' + sh.exit_code + since;
    return {
      icon: 'terminal', label: 'shell', text,
      tip: (running ? '正在执行：' : '最近一次：') + sh.command,
      cls: running ? 'warn' : (sh.ok ? '' : 'danger'),
    };
  }
  if (kind === 'context') {
    const c = s.context;
    // 窗口登记为 0 = 本轮没拿到窗口：按后端 128K 兜底算占用，与卡片同一份口径。
    const win = Number((c && c.window) || 0) || 128000;
    const pct = c ? Math.min(100, (Number(c.total_tokens || 0) / win) * 100) : null;
    const text = c
      ? (c.exact ? '' : '≈') + fmtTokens(c.total_tokens) + ' tok · ' + pct.toFixed(1) + '%'
      : '上下文 —';
    const tip = c
      ? '上下文：' + (c.exact ? '供应商 usage（精确）' : '按字符估算') +
        '；' + fmtTokens(c.total_tokens) + ' / ' + fmtTokens(win) + ' tokens'
      : '已经有模型调用后显示上下文用量';
    return { icon: 'chart', label: '上下文用量', text, tip, cls: ctxChipClass(pct) };
  }
  if (kind === 'tools') {
    return { icon: 'gear', label: '工具与压缩', text: '工具 · 压缩', tip: '压缩上下文（/compact）', cls: '' };
  }
  // work
  const work = s.work;
  const head = work && work.head;
  let text = 'work …';
  if (s.workError) text = 'work 不可用';
  else if (work) text = head ? '#' + head.id + ' work · ' + timeAgo(head.time) : 'work 空';
  return {
    icon: 'git', label: '共享区提交', text,
    tip: head ? ('#' + head.id + ' ' + head.author + '：' + head.message) : '共享区提交历史',
    cls: s.workError ? 'warn' : '',
  };
}

/// chip 的点击动作：按当前显示的会话对象取，不捕获建节点时的旧 s（会话对象替换 / 切回都对得上）。
function chipAction(kind, chip) {
  const cur = statusView && state.sessions.get(statusView.sid);
  if (!cur || state.activeSid !== cur.sid) return;
  if (kind === 'permission') openPermissionMenu(chip, cur);
  else if (kind === 'thinking') openThinkingMenu(chip, cur);
  else if (kind === 'shell') openShellCard(cur, chip);
  else if (kind === 'context') openContextCard(cur, chip);
  else if (kind === 'tools') openToolsMenu(chip, cur);
  else if (kind === 'work') openWorkCard(cur, chip);
}

/// 新建一个 chip 节点（只在整栏重建或槽位新增时调用）。context / tools 保留原有调用形状（末尾下箭头）。
function buildChip(kind, s) {
  const view = chipView(kind, s);
  const withCaret = kind === 'context' || kind === 'tools';
  let chip;
  chip = ui.statusChip({
    icon: view.icon, text: view.text, label: view.label, title: view.tip, cls: view.cls,
    onClick: withCaret ? () => chipAction(kind, chip) : undefined,
  });
  chip.onclick = () => chipAction(kind, chip);
  return chip;
}

/// 原地刷新一个已有 chip 的文案 / tip / 配色（不换节点，保住 anchor / 焦点 / 悬停态）。
function paintChip(kind, chip, s) {
  const view = chipView(kind, s);
  const t = chipTextNode(chip);
  if (t) t.textContent = view.text;
  if (view.tip) chip.dataset.tip = view.tip;
  else delete chip.dataset.tip;
  chip.className = 'status-chip' + (view.cls ? ' ' + view.cls : '');
}

function isExpanded(chip) {
  const v = chip.getAttribute ? chip.getAttribute('aria-expanded') : (chip.attrs && chip.attrs['aria-expanded']);
  return v === 'true';
}

function buildStatusbar(box, s) {
  box.innerHTML = '';
  const inner = doc.createElement('div');
  inner.className = 'session-status-inner';
  inner.tabIndex = 0;
  inner.setAttribute('role', 'group');
  inner.setAttribute('aria-label', '会话状态，可横向滚动');
  bindStatusDrag(inner);
  const chips = {};
  for (const kind of slotKinds(s)) {
    const chip = buildChip(kind, s);
    chips[kind] = chip;
    inner.appendChild(chip);
  }
  const bar = doc.createElement('div');
  bar.className = 'session-status-bar';
  const prev = statusScrollBtn('prev', '向左滚动', inner, -1);
  const next = statusScrollBtn('next', '向右滚动', inner, 1);
  bar.appendChild(prev);
  bar.appendChild(inner);
  bar.appendChild(next);
  box.appendChild(bar);
  statusView = { sid: s.sid, bar, inner, prev, next, chips, print: '', kinds: '' };
  statusScroll = { inner, prev, next };
  updateStatusScroll();
}

/// 同一会话内的槽位差异：就地增删 / 重排节点（保留已有 chip 节点与横向滚动位置）。
function reconcileStatusbar(s) {
  const view = statusView;
  const kinds = slotKinds(s);
  for (const kind of Object.keys(view.chips)) {
    if (kinds.indexOf(kind) >= 0) continue;
    const chip = view.chips[kind];
    // 锚在这枚被移除的 chip 上的卡片 / tip 不能留成孤儿。
    if (isExpanded(chip)) ui.closePopover();
    if (chip.parentNode === view.inner) view.inner.removeChild(chip);
    delete view.chips[kind];
  }
  let same = view.inner.children.length === kinds.length;
  for (const kind of kinds) {
    if (!view.chips[kind]) {
      view.chips[kind] = buildChip(kind, s);
      same = false;
    } else {
      paintChip(kind, view.chips[kind], s);
    }
  }
  if (same) {
    for (let i = 0; i < kinds.length; i += 1) {
      if (view.inner.children[i] !== view.chips[kinds[i]]) { same = false; break; }
    }
  }
  if (!same) for (const kind of kinds) view.inner.appendChild(view.chips[kind]);
  updateStatusScroll();
}

function syncStatusbar(s) {
  const box = $('#session-status');
  if (!box) return;
  if (!s || state.activeSid !== s.sid) {
    if (statusView) {
      ui.closePopover();
      ui.closeMenu();
      statusView = null;
      statusScroll = { inner: null, prev: null, next: null };
    }
    box.classList.add('hidden');
    box.innerHTML = '';
    return;
  }
  box.classList.remove('hidden');
  const print = statusPrintOf(s);
  const kinds = slotKinds(s).join(',');
  if (!statusView || statusView.sid !== s.sid) {
    // 切会话：整栏重建（旧 chip 的闭包 / 定位锚点都属于上一个会话）。卡片与菜单一起收掉。
    ui.closePopover();
    ui.closeMenu();
    buildStatusbar(box, s);
  } else if (statusView.print !== print || statusView.kinds !== kinds) {
    reconcileStatusbar(s);
  }
  statusView.print = print;
  statusView.kinds = kinds;
  paintShellCard();
  paintContextCard();
}

/// 当前显示在状态栏里的某类 chip（共享区卡加载完成重开时取稳定锚点）。
function currentStatusChip(kind) {
  return statusView && statusView.chips ? (statusView.chips[kind] || null) : null;
}

/// 挂载：装配依赖并把本模块的入口交给组装点。
export function mount(root, deps) {
  ({ g, doc, state, api, ui, app } = deps);
  ({ icon } = ui);
  if (g && g.addEventListener) g.addEventListener('resize', () => updateStatusScroll());
  Object.assign(root, { openPermissionMenu, openThinkingMenu, switchThinking, switchPermission, syncStatusbar, currentStatusChip });
}
