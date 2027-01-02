/* 目的：左侧栏——会话历史树、铅笔菜单、抽屉与宽窄布局。
 * 管：renderSidebar / renderHistory（工作区分组 + 会话树）/ hydrateHistory / openHistory / deleteHistory / setupSidebar 与抽屉开合。
 * 不管：不拉历史、不改会话内容；打开会话与改配置都走 app 上的入口。
 * 联动：会话读法来自 app/stores/sessions.js；弹层来自 app/ui；刷新走 app.refreshState。 */

import { activePath, generating } from '../../stores/sessions.js';
import { fmtDateTime } from '../../core/format.js';
import { sandboxCapabilities, sessionCapabilities } from '../../stores/state.js';
import { sidebarCopy } from './copy.js';
import { attachSplitter } from '../../ui/splitter.js';
import { getLayout, setLayout } from '../../core/layout.js';

let g, doc, state, api, ui, app;
let fold, h, icon;
const absorb = (...a) => app.absorb(...a);
const commandUrl = (...a) => app.commandUrl(...a);
const absorbEvents = (...a) => app.absorbEvents(...a);
const eventError = (...a) => app.eventError(...a);
const openConfig = (...a) => app.openConfig(...a);
const openWizard = (...a) => app.openWizard(...a);
const refreshState = (...a) => app.refreshState(...a);
const renderAll = (...a) => app.renderAll(...a);
const setActive = (...a) => app.setActive(...a);

/// 选择器简写：模块内的 DOM 查找一律走注入的 doc。
const $ = (sel) => doc.querySelector(sel);

/// 行尾铅笔菜单：打开 / 编辑配置 / 停止会话 / 归档 / 删除
/// （子会话多一项「打开父会话」，不给删除；已归档的只给「恢复归档」与删除）。
/// 已停止的不再给「停止会话」：恢复入口在只读条的「启用会话」，避免同一个动作出现两处。
function historyMenu(h) {
  const busy = generating(h.name);
  const stopped = h.run === 'stopped';
  const archived = h.run === 'archived';
  /** @type {Array<{label?: string, icon?: string, disabled?: boolean, reason?: string, sep?: boolean, danger?: boolean, onClick?: () => void}>} */
  const items = [
    { label: '打开', icon: 'folder', onClick: () => openHistory(h.name) },
    {
      label: '编辑配置',
      icon: 'pencil',
      disabled: busy || archived,
      reason: archived ? '这条会话已归档：先「恢复归档」再改配置'
        : busy ? '该会话正在生成中：先「中断」或等它结束，再改配置' : '',
      onClick: () => openConfig(h.name),
    },
  ];
  if (h.parent) items.splice(1, 0, { label: '打开父会话', icon: 'chevron', onClick: () => openHistory(h.parent) });
  if (archived) {
    items.push({ label: '恢复归档', icon: 'restore', onClick: () => restoreHistory(h.name) });
  } else {
    // 停止会话 = 冻结整棵子树（派发与唤醒都拒），与输入键的「中断」不是一回事。
    if (!stopped) items.push({ label: '停止会话', icon: 'pause', onClick: () => stopHistory(h.name) });
    items.push({ label: '归档', icon: 'archive', onClick: () => archiveHistory(h.name) });
  }
  if (!h.parent) {
    items.push({ sep: true });
    items.push({ label: '删除', icon: 'close', danger: true, onClick: () => deleteHistory(h.name) });
  }
  return items;
}

/// 状态灯的词表：颜色 + 一句 title/aria（颜色之外还有一种可读的说法）。
const LAMP_TIP = { run: '进行中', wait: '等你裁决', stop: '已停止', idle: '闲置', archived: '已归档' };

/* 会话状态灯：归并与停止是持久事实，等裁决其次，再看"这一刻在不在跑"，剩下是闲置。
 * 纯函数（不碰 DOM）——颜色判据能在冒烟里直接钉住。 */
export function lampOf(h, live, runningNames) {
  if (!h) return 'idle';
  if (h.run === 'archived') return 'archived';
  if (h.run === 'stopped') return 'stop';
  if (live && live.pending) return 'wait';
  // 本页已经收到过运行态事件时，事件事实优先于快照对账副本。
  const running = live && live.running_known
    ? !!live.running
    : (!!(live && live.running) || !!(runningNames && runningNames.has(h.name)));
  return running && !h.done ? 'run' : 'idle';
}

/// 行首那颗灯：颜色表状态，title 与 aria-label 给同一句可读说明。
function lampDot(lamp) {
  const dot = doc.createElement('span');
  dot.className = 'hdot ' + lamp;
  dot.dataset.tip = LAMP_TIP[lamp];
  dot.setAttribute('aria-label', LAMP_TIP[lamp]);
  return dot;
}

/* 工作区一行：名字 + 「+」（在这个工作区里开会话）+ 「⋯」（删除）。
 * 整行都是折叠开关：点名字这一条就收起 / 展开，不另设箭头——多一个箭头就多一个要瞄准的点。
 * 会话树**按工作区分组**：树的根一定归某个工作区，空工作区也占一行（否则新建完看不见入口）。
 * 折叠态记在 state.wsClosed 里：默认全展开，用户收起过的不再被重画抢回去。 */
export function workspaceRow(ws) {
  const closed = state.wsClosed.has(ws.id);
  const label = ws.name || ws.id;
  const row = doc.createElement('div');
  row.className = 'ws-item' + (closed ? ' closed' : '') + (ws.root_missing ? ' bad' : '');
  row.setAttribute('role', 'button');
  row.tabIndex = 0;
  row.setAttribute('aria-expanded', closed ? 'false' : 'true');
  row.dataset.tip = label + '\n' + (ws.root ? ws.root : '共享区在产品内') +
    '\n创建于 ' + fmtDateTime(ws.created_at) +
    (ws.root_missing ? '\n外部根已失联：目录被移走或删除，可用「更改根目录」接回' : '');
  const toggle = () => {
    if (closed) state.wsClosed.delete(ws.id); else state.wsClosed.add(ws.id);
    renderHistory();
  };
  row.onclick = toggle;
  row.onkeydown = (e) => {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    e.preventDefault();
    toggle();
  };
  const name = doc.createElement('span');
  name.className = 'ws-name'; name.textContent = label;
  row.appendChild(name);
  if (ws.root_missing) {
    const badge = doc.createElement('span');
    badge.className = 'badge-soft warn ws-missing'; badge.textContent = '失联';
    row.appendChild(badge);
  }
  const add = ui.iconButton({ icon: 'plus', label: '在这个工作区开会话', tip: '在这个工作区开会话', cls: 'ws-add' });
  add.onclick = (e) => { e.stopPropagation(); openWizard(ws); };
  const more = ui.iconButton({ icon: 'more', label: '工作区操作', tip: '', cls: 'ws-more' });
  more.onclick = (e) => { e.stopPropagation(); ui.menu(more, workspaceMenu(ws)); };
  row.appendChild(add); row.appendChild(more);
  return row;
}

/* 工作区行尾的菜单：开会话 / 重命名 / 更改根目录（仅外部根）/ 在文件夹显示 / 删除工作区。
 * 删工作区连带它下面所有会话树（含归档）——一次确认里把树数、会话名与外部根说清，避免"以为只删了个目录"。
 * 重命名只换显示名（存储键与会话绑定不动）；更改根目录把共享区换绑到另一个路径，同目录移动/改名无缝。
 * 在文件夹显示拉起宿主文件管理器定位到共享区根（产品内工作区定位到产品内共享区）。 */
export function workspaceMenu(ws) {
  /** @type {Array<{label?: string, icon?: string, disabled?: boolean, reason?: string, sep?: boolean, danger?: boolean, onClick?: () => void}>} */
  const items = [
    { label: '在这个工作区开会话', icon: 'plus', onClick: () => openWizard(ws) },
    { label: '重命名工作区', icon: 'pencil', onClick: () => renameWorkspace(ws) },
  ];
  if (ws.root) items.push({ label: '更改根目录', icon: 'restore', onClick: () => rebindWorkspace(ws) });
  items.push({ label: '在文件夹显示', icon: 'folder', onClick: () => revealWorkspace(ws) });
  items.push({
    label: '重建历史…',
    icon: 'restore',
    disabled: !(ws.trees || []).length,
    reason: '这个工作区还没有会话树，还没有可重建的提交历史',
    onClick: () => rebuildWorkspaceHistory(ws),
  });
  items.push({ sep: true }, { label: '删除工作区', icon: 'close', danger: true, onClick: () => deleteWorkspace(ws) });
  return items;
}

/// 在文件夹显示：fire-and-forget 拉起宿主文件管理器；外部根失联时后端如实报错，这里原文呈现。
async function revealWorkspace(ws) {
  try {
    await api('POST', commandUrl('reveal_workspace_root'), { workspace: ws.id });
  } catch (err) { ui.notice('操作失败', err.message, 'err'); }
}

/// 重建历史：只把共享区主 work 的 HEAD 连续链合成一个提交；会话 work 的同步基线不动。
async function rebuildWorkspaceHistory(ws) {
  const work = (ws.trees || [])[0];
  if (!work) return;
  const message = await ui.promptBox('重建历史',
    '把工作区「' + ws.name + '」共享区主线的全部提交合并成一个新提交。\n' +
    '文件内容不变，提交号会变化；各会话 work 在自己的同步基线里保留差异，不阻止本次重建。\n' +
    '请填写新的提交说明：',
    '重建共享区历史', '继续');
  if (message === null) return;
  const trimmed = message.trim();
  if (!trimmed) { ui.notice('重建历史', '提交说明不能为空。', 'warn'); return; }
  const ok = await ui.confirmBox('确认重建历史',
    '工作区「' + ws.name + '」共享区当前主线历史会被替换为一个新提交。\n' +
    '这不是回档：文件内容不变。已进入上游的共享区历史不能这样改写。',
    '重建历史', true);
  if (!ok) return;
  try {
    const r = await api('POST', commandUrl('work_history_squash'), { work, message: trimmed });
    const report = r.report || r;
    if (app.refreshDomainState) await app.refreshDomainState(); else await refreshState();
    await app.refreshSessionState(null);
    for (const row of (state.history || [])) {
      if (row.workspace === ws.id && state.sessions.get(row.name)) app.loadWork(row.name, true);
    }
    renderAll();
    ui.toast('ok', '已重建历史：' + report.folded + ' 个提交合并成 #' + report.head);
  } catch (err) {
    ui.notice('重建历史失败', err.message, 'err');
  }
}

/// 重命名工作区：只改显示名；名字可重名，非空、≤64 字符由后端校验，这里只挡空输入。
async function renameWorkspace(ws) {
  if (state.workspaceError) { ui.notice('工作区记录错误', '工作区记录存在错误，相关写操作已停用。请先修复工作区配置并重新读取：' + state.workspaceError, 'err'); return; }
  const next = await ui.promptBox('重命名工作区',
    '只改显示名：存储键与它下面会话的绑定都不动。名字可以和其它工作区重名。',
    ws.name, '重命名');
  if (next === null || !next.trim()) return;
  const name = next.trim();
  try {
    await api('POST', commandUrl('rename_workspace'), { workspace: ws.id, name });
    if (app.refreshDomainState) await app.refreshDomainState(); else await refreshState();
    await app.refreshSessionState(null);
    renderAll();
    ui.toast('ok', '已重命名工作区：' + name);
  } catch (err) { ui.notice('操作失败', err.message, 'err'); }
}

/// 更改根目录：填新路径。后端判落点身份——同目录（移动/改名）无缝换绑；
/// 身份不同先报错，这里把报错原文给用户确认后再带 confirm=true 重试（换到另一个目录是显式决定）。
async function rebindWorkspace(ws) {
  if (state.workspaceError) { ui.notice('工作区记录错误', '工作区记录存在错误，相关写操作已停用。请先修复工作区配置并重新读取：' + state.workspaceError, 'err'); return; }
  const next = await ui.promptBox('更改根目录',
    '工作区「' + ws.name + '」现在的根：\n' + ws.root +
    '\n填新的根目录路径；同一个目录移动或改名后的新位置可以直接换绑。',
    ws.root, '更改根目录');
  if (next === null || !next.trim()) return;
  const root = next.trim();
  try {
    await api('POST', commandUrl('rebind_workspace_root'), { workspace: ws.id, root });
  } catch (err) {
    if (!String(err.message).includes('落点身份不同')) { ui.notice('操作失败', err.message, 'err'); return; }
    const ok = await ui.confirmBox('换绑到另一个目录',
      err.message + '\n确认把工作区「' + ws.name + '」的共享区换绑到这个新目录？', '确认换绑', true);
    if (!ok) return;
    try {
      await api('POST', commandUrl('rebind_workspace_root'), { workspace: ws.id, root, confirm: true });
    } catch (err2) { ui.notice('操作失败', err2.message, 'err'); return; }
  }
  if (app.refreshDomainState) await app.refreshDomainState(); else await refreshState();
  await app.refreshSessionState(null);
  renderAll();
  ui.toast('ok', '已更改根目录：' + ws.name);
}

/// 删除工作区：先让它下面的每棵树走会话删除链（子会话 + 树目录），
/// 最后撤工作区自己的授权/目录/台账；外部根目录只卸载，里面的文件不动。
async function deleteWorkspace(ws) {
  if (state.workspaceError) { ui.notice('工作区记录错误', '工作区记录存在错误，相关写操作已停用。请先修复工作区配置并重新读取：' + state.workspaceError, 'err'); return; }
  const trees = (ws.trees || []).length;
  const rows = (state.history || []).filter((h) => h.workspace === ws.id);
  const lines = [
    '删除工作区「' + ws.name + '」？',
    '它下面的 ' + trees + ' 棵会话树、' + rows.length + ' 条会话（含归档）会一起被永久删除。',
  ];
  if (rows.length) lines.push('· ' + rows.map((h) => h.name).join('、'));
  if (ws.root) lines.push('共享区绑的是外部目录 ' + ws.root + '：那里的文件保留，不会被删除。');
  else lines.push('共享区在产品内：这个工作区的目录会连同记录一起回收。');
  if (!(await ui.confirmBox('删除工作区', lines.join('\n'), '删除工作区'))) return;
  try {
    const r = await api('POST', commandUrl('delete_workspace'), { workspace: ws.id });
    for (const row of rows) {
      state.sessions.delete(row.name);
      state.views.delete(row.name);
    }
    if (rows.some((row) => row.name === state.activeSid)) {
      const it = state.sessions.keys().next();
      state.activeSid = it.done ? null : it.value;
    }
    state.wsClosed.delete(ws.id);
    if (app.refreshDomainState) await app.refreshDomainState(); else await refreshState();
    await app.refreshSessionState(null);
    renderAll();
    ui.toast('ok', '已删除工作区：' + ws.name + ((r && r.sessions) ? '（' + r.sessions + ' 条会话）' : ''));
  } catch (err) { ui.notice('操作失败', err.message, 'err'); }
}

/// 两档按钮（会话 / 归档）在 JS 里建：HTML 只留 #ws-filter 容器，替身 DOM 上也能接线。
let wsTabs = [];
const WS_MODES = [['active', '会话'], ['archived', '归档']];

function ensureTabs() {
  const filter = $('#ws-filter');
  if (!filter || wsTabs.length) return wsTabs;
  for (const [mode, label] of WS_MODES) {
    const b = doc.createElement('button');
    b.type = 'button';
    b.className = 'ws-tab' + (mode === 'active' ? ' on' : '');
    b.dataset.mode = mode;
    b.setAttribute('role', 'tab');
    b.setAttribute('aria-selected', mode === 'active' ? 'true' : 'false');
    b.textContent = label;
    b.onclick = () => { state.wsMode = mode; renderHistory(); };
    wsTabs.push(b);
    filter.appendChild(b);
  }
  return wsTabs;
}

/// 两档切换：会话（还活着的树）/ 归档（从主列表收起的）。工作区行两档都在——
/// 归档会话也要能按工作区找、点开、恢复或删除。
function renderWsTabs(mode) {
  for (const b of ensureTabs()) {
    const on = b.dataset.mode === mode;
    b.classList.toggle('on', on);
    b.setAttribute('aria-selected', on ? 'true' : 'false');
  }
}

function renderHistory() {
  const wsBox = $('#workspace-list');
  if (!wsBox) return;
  wsBox.innerHTML = '';
  const items = state.history || [];
  if (!state.wsClosed) state.wsClosed = new Set();
  const mode = state.wsMode === 'archived' ? 'archived' : 'active';
  renderWsTabs(mode);
  // 活跃路径的祖先自动展开一次（切换会话时）；用户手动折叠后不再被抢回去。
  // 判据绑在「切到了哪个会话」上：只有换了会话才展开它所在的工作区，
  // 否则每次重画（点折叠、切档、刷新）都会把用户刚收起的那一行抢回展开态。
  const active = items.find((x) => x.name === state.activeSid);
  if (state.autoOpenWsFor !== state.activeSid) {
    state.autoOpenWsFor = state.activeSid;
    if (active && active.workspace) state.wsClosed.delete(active.workspace);
  }
  if (state.autoOpenedFor !== state.activeSid) {
    state.autoOpenedFor = state.activeSid;
    for (const n of activePath()) {
      const h = items.find((x) => x.name === n);
      if (h && h.parent) state.treeOpen.add(h.parent);
    }
  }
  // 每档只铺自己那一批：活跃档跳过归档，归档档只走归档。
  const by = new Map();
  for (const h of items) {
    if ((h.run === 'archived') !== (mode === 'archived')) continue;
    const p = h.parent || '';
    if (!by.has(p)) by.set(p, []);
    by.get(p).push(h);
  }
  const roots = by.get('') || [];
  const places = state.workspaces || [];
  const known = new Map(places.map((w) => [w.id, w]));
  const damaged = Array.isArray(state.historyDamaged) ? state.historyDamaged : [];
  // 工作区段：按后端给的顺序铺；每行下面是它的树（树的根按 parent 递归展开）。
  for (const ws of places) {
    wsBox.appendChild(workspaceRow(ws));
    if (state.wsClosed.has(ws.id)) continue;
    const into = doc.createElement('div');
    into.className = 'ws-kids';
    if (mode === 'archived') {
      renderArchivedGroup(into, (h) => h.workspace === ws.id);
      if (!(state.history || []).some((h) => h.run === 'archived' && h.workspace === ws.id)) {
        const empty = doc.createElement('div');
        empty.className = 'ws-empty';
        empty.textContent = '（这个工作区没有归档会话）';
        into.appendChild(empty);
      }
    } else {
      // 从空父名起画这棵工作区的树（branch 画的是「某个父下面的子」）；accept 只放本工作区的树进来。
      const before = into.children.length;
      branch('', into, by, (h) => h.workspace === ws.id);
      const drewRows = into.children.length > before;
      const treeCount = (ws.trees || []).length;
      if (!treeCount) {
        const empty = doc.createElement('div');
        empty.className = 'ws-empty';
        empty.textContent = '（这个工作区还没有会话：点 + 开一个）';
        into.appendChild(empty);
      } else if (!drewRows) {
        // 有会话树却没有本档的记录可画：把「记录为什么不在树上」说清，有损坏条目就指向下方那一组。
        const hint = doc.createElement('div');
        hint.className = 'ws-empty ws-trees-unloaded';
        hint.textContent = sidebarCopy.wsTreesUnloaded(treeCount, damaged.length);
        into.appendChild(hint);
      }
    }
    wsBox.appendChild(into);
  }
  if (!places.length) {
    const empty = doc.createElement('div');
    empty.className = 'ws-empty';
    empty.textContent = '（还没有工作区：点上面的 + 新建一个）';
    wsBox.appendChild(empty);
  }
  // 没归入任何已知工作区的会话（工作区被删 / 旧记录）：两档都单独列出来，不让记录无声消失。
  // 归档档里这些会话的父可能在别处，所以判据看「这一档里有没有散落的条目」，而不是只看根行。
  const stray = items.filter((h) => ((h.run === 'archived') === (mode === 'archived')) && !known.has(h.workspace));
  if (stray.length) {
    const head = doc.createElement('div');
    head.className = 'history-archived-group';
    head.textContent = '未归入工作区';
    wsBox.appendChild(head);
    if (mode === 'archived') renderArchivedGroup(wsBox, (h) => !known.has(h.workspace));
    else branch('', wsBox, by, (h) => !known.has(h.workspace));
  }
  // 记录损坏被后端跳过的会话：两档都单列在最后，不给打开动作（记录不在树上）；点行看错误与相对路径。
  if (damaged.length) {
    const head = doc.createElement('div');
    head.className = 'history-archived-group';
    head.textContent = sidebarCopy.damaged.group(damaged.length);
    wsBox.appendChild(head);
    for (const d of damaged) wsBox.appendChild(damagedRow(d));
  }
  if (!items.length && !places.length && !damaged.length) {
    const empty = doc.createElement('div');
    empty.className = 'ws-empty';
    empty.textContent = '（还没有工作区和会话：点上面的 + 新建一个工作区）';
    wsBox.appendChild(empty);
  }
}

/// 记录损坏行：只说明事实，不给打开 / 铅笔（记录没有载入）；点行或 Enter / 空格看错误与相对路径。
function damagedRow(d) {
  const row = doc.createElement('div');
  row.className = 'history-item damaged bad';
  row.dataset.tip = sidebarCopy.damaged.tip(d.name, d.error, d.path);
  row.setAttribute('role', 'button');
  row.tabIndex = 0;
  const show = () => ui.notice(
    sidebarCopy.damaged.noticeTitle,
    sidebarCopy.damaged.notice(d.name, d.error, d.path),
    'warn'
  );
  row.onclick = show;
  row.onkeydown = (e) => {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    e.preventDefault();
    show();
  };
  const sp = doc.createElement('span'); sp.className = 'history-toggle'; row.appendChild(sp);
  const name = doc.createElement('span');
  name.className = 'hname'; name.textContent = d.name;
  const mark = doc.createElement('span');
  mark.className = 'badge-soft warn';
  mark.textContent = sidebarCopy.damaged.mark;
  row.appendChild(name); row.appendChild(mark);
  return row;
}

/// 一棵会话树：`parent` 名下的子行 + 递归的子子行（每个会话按名字挂在自己的父下）。
/// accept 是画这一组的判据（按工作区分组 / 孤儿组）：只过滤根行，子行沿同一裁决继续。
function branch(parent, into, by, accept) {
    for (const h of (by.get(parent) || [])) {
      if (accept && !accept(h)) continue;
      const row = doc.createElement('div');
      row.className = 'history-item' + (h.workspace_missing ? ' bad' : '');
      row.dataset.tip = h.name + '\n' + (h.workspace_missing ? '工作区已不存在：只能查看记录，不能启用' : '点击打开会话');
      row.setAttribute('role', 'button');
      row.tabIndex = 0;
      row.onclick = () => openHistory(h.name);
      row.onkeydown = (e) => {
        if (e.key !== 'Enter' && e.key !== ' ') return;
        e.preventDefault();
        openHistory(h.name);
      };
      const kids = by.get(h.name) || [];
      const open = state.treeOpen.has(h.name);
      if (kids.length) {
        const t = doc.createElement('button');
        t.type = 'button';
        t.className = 'history-toggle' + (open ? ' open' : '');
        const toggleTip = open ? '收起子会话' : '展开子会话';
        t.dataset.tip = toggleTip;
        t.setAttribute('aria-label', toggleTip);
        t.appendChild(ui.icon('chevron'));
        t.onclick = (e) => {
          e.stopPropagation();
          if (open) state.treeOpen.delete(h.name); else state.treeOpen.add(h.name);
          renderHistory();
        };
        row.appendChild(t);
      } else {
        const sp = doc.createElement('span'); sp.className = 'history-toggle'; row.appendChild(sp);
      }
      const name = doc.createElement('span');
      name.className = 'hname'; name.textContent = h.name;
      const mode = doc.createElement('span'); mode.className = 'hmode';
      // 运行状态改由行首的灯表达（颜色 + 悬停小卡片），文字只留类型与不可用原因。
      const live = state.sessions.get(h.name);
      // 记录的执行环境来自落盘 meta（h.sandbox 是声明：策略 id + 定版），能不能跑由后端视图说了算。
      const recorded = (h.sandbox && h.sandbox.policy) || '';
      const liveView = state.views.get(h.name);
      // 归属由外层的「工作区」段表达，行里只留类型与不可用原因（子会话沿树继承，不重复标）。
      mode.textContent = app.typeLabel(h.agent) +
        (liveView && liveView.sandbox_ready === false ? '·执行环境不可用' + (recorded ? '（' + recorded + '）' : '') : '') +
        (h.workspace_missing ? '·工作区不存在' : '');
      const pencil = ui.iconButton({ icon: 'pencil', label: '会话操作', tip: '', cls: 'hpen' });
      pencil.onclick = (e) => { e.stopPropagation(); ui.menu(pencil, historyMenu(h)); };
      row.appendChild(lampDot(lampOf(h, live, state.running)));
      row.appendChild(name); row.appendChild(mode); row.appendChild(pencil);
      into.appendChild(row);
      if (kids.length && open) {
        const wrap = doc.createElement('div'); wrap.className = 'history-kids';
        branch(h.name, wrap, by, accept);
        into.appendChild(wrap);
      }
    }
}

/* 归档档里的一组（某个工作区 / 孤儿）：**按主会话名归类**——归档的子会话要让人一眼看出
 * 它属于哪个主会话，而不是散成一堆同名子会话（用户明确要求）。
 * 行尾铅笔菜单仍给「恢复归档」与删除：这一档就是用户处理归档的地方。 */
function renderArchivedGroup(into, accept) {
  const items = (state.history || []).filter((h) => h.run === 'archived' && accept(h));
  if (!items.length) return;
  const groups = new Map();
  for (const it of items) {
    const root = it.parent || it.name;
    if (!groups.has(root)) groups.set(root, []);
    groups.get(root).push(it);
  }
  for (const [root, rows] of groups) {
    if (rows.some((r) => r.parent)) {
      const gt = doc.createElement('div');
      gt.className = 'history-archived-group';
      gt.textContent = '主会话：' + root;
      gt.dataset.tip = '这些子会话归档自「' + root + '」';
      into.appendChild(gt);
    }
    for (const it of rows) into.appendChild(archivedRow(it));
  }
}

/// 归档行的最小版式：名字 + ·已归档 + 铅笔菜单；点开是只读视图，恢复从菜单或只读条走。
function archivedRow(it) {
  const row = doc.createElement('div');
  row.className = 'history-item archived';
  row.dataset.tip = it.name + '\n已归档：点开只读查看，可「恢复归档」';
  row.setAttribute('role', 'button');
  row.tabIndex = 0;
  row.onclick = () => openHistory(it.name);
  row.onkeydown = (e) => {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    e.preventDefault();
    openHistory(it.name);
  };
  const sp = doc.createElement('span'); sp.className = 'history-toggle'; row.appendChild(sp);
  const name = doc.createElement('span');
  name.className = 'hname'; name.textContent = it.name;
  const mode = doc.createElement('span'); mode.className = 'hmode';
  mode.textContent = '·已归档 ' + app.typeLabel(it.agent);
  const pencil = ui.iconButton({ icon: 'pencil', label: '会话操作', tip: '', cls: 'hpen' });
  pencil.onclick = (e) => { e.stopPropagation(); ui.menu(pencil, historyMenu(it)); };
  row.appendChild(lampDot('archived'));
  row.appendChild(name); row.appendChild(mode); row.appendChild(pencil);
  return row;
}

/* 记的执行环境在本机现在跑不了：**不拦打开**（记录是用户的），只主动把原因与出路说清。
 * 判据只有后端给的 sandbox_ready，不按策略名分支——新增策略不改这里。 */
function warnIfSandboxUnavailable(name) {
  const view = (state.history || []).find((h) => h.name === name);
  const recorded = (view && view.sandbox && view.sandbox.policy) || '';
  const live = state.views.get(name);
  if (!live || live.sandbox_ready !== false) return;
  const missing = (live.sandbox_missing || []).join('；') || '本机不具备这个执行环境的前置条件';
  ui.notice(
    sidebarCopy.sandboxUnavailable.title + (recorded ? '（' + recorded + '）' : ''),
    '原因：' + missing + '。\n\n' + sidebarCopy.sandboxUnavailable.kept + '\n' + sidebarCopy.sandboxUnavailable.enable,
    'warn'
  );
}

/** **历史与实时合流**：后端把盘上转录与"事件台上它之外的尾巴"一次给全，这里只**按序 append**。
 * 合流时的头部序号 = 这条会话的**水位**：水位以下的批次已经在这份合流里给过了，之后收到的一律丢掉。
 * 为什么必须这样：从前前端自己合并「盘上转录」与「事件台重放」两个来源，而行没有共同身份
 * （notice/node_started 这类行根本没有 id），只要补水先于重放完成，整段记录就会重复一遍（真机症状）。 */
async function hydrateHistory(s) {
  if (!s || s.hydrating || s.hydrated) return;
  s.hydrating = true;
  let got = null;
  try {
    got = await api('GET', '/api/history/' + encodeURIComponent(s.sid));
  } catch (err) { eventError(err); }
  if (got) {
    for (const ev of (got.events || [])) absorb(s, ev);
    for (const ev of (got.live || [])) absorb(s, ev);
    if (typeof got.head === 'number') s.floor = got.head;
    // 状态槽只活在本进程里：重启 / 重建后按转录派生的快照补上（已有的实时快照更新，不覆盖）。
    if (got.shell && !s.shell) s.shell = got.shell;
  }
  // 合流期间到达的实时批次先攒着；水位定好后按同一把尺子接上（水位及以上的才接）。
  const buffered = s.buffer || [];
  s.buffer = [];
  for (const item of buffered) {
    if (item && (typeof s.floor !== 'number' || item.seq > s.floor)) {
      absorbEvents(s, item.events || []);
    }
  }
  s.hydrating = false;
  s.hydrated = true;
  renderAll();
}

async function openHistory(name) {
  const existing = state.sessions.get(name);
  if (existing && !existing.readonly) {
    // 事件建出来的会话还没补过盘上转录：先补，再显示（否则只有刷新之后的新行）。
    hydrateHistory(existing);
    setActive(name);
    warnIfSandboxUnavailable(name);
    if (isNarrow()) closeDrawer();
    return;
  }
  try {
    const r = await api('GET', '/api/history/' + encodeURIComponent(name));
    const s = {
      sid: name, agent: (r.meta && r.meta.agents && r.meta.agents[0] && r.meta.agents[0].name) || '', title: name,
      parent: (r.meta && r.meta.parent) || null,
      // 历史回放同样按工作台能力位画行内动作（回档/恢复留档）：视图由 /api/state 给。
      capabilities: sessionCapabilities(state.views && state.views.get(name)),
      sandbox_capabilities: sandboxCapabilities(state.views && state.views.get(name)),
      lines: [], live: [], pending: null, sending: false,
      running: false, working: null, running_known: false,
      activating: false, continue_action: null,
      context: null, shell: r.shell || null, work: null, workAt: 0, workDirty: false, workError: '',
      permission_profile: '', permission_label: '', thinking: null,
      usage_totals: null,
      permission_narrowed: false, permission_parent: null,
      done: true, awaiting: null, readonly: true, fold: {}, scroll: {},
    };
    const hist = (state.history || []).find((x) => x.name === name);
    s.workspace_id = (hist && hist.workspace) || '';
    const wsTop = (state.workspaces || []).find((w) => w.id === s.workspace_id) || null;
    s.workspace_name = (wsTop && wsTop.name) || s.workspace_id;
    s.workspace_root = (wsTop && wsTop.root) || null;
    s.workspace_missing = !!(hist && hist.workspace_missing) || !!(s.workspace_id && !wsTop);
    s.run = (hist && hist.run) || 'active';
    // 历史回放也显示累计花费与约定文档名单：都是落盘事实（meta），不是运行态。
    const meta = r.meta || {};
    s.usage_totals = meta.usage_totals || null;
    s.context_docs = Array.isArray(meta.context_docs) ? meta.context_docs.slice() : [];
    s.hydrated = true;
    // 合流：盘上转录 + 事件台尾巴一次给全；水位 = 合流时的头部（之后的实时批次照收）。
    if (typeof r.head === 'number') s.floor = r.head;
    state.sessions.set(name, s);
    for (const ev of (r.events || [])) absorb(s, ev);
    for (const ev of (r.live || [])) absorb(s, ev);
    setActive(name);
    renderAll();
    warnIfSandboxUnavailable(name);
    // 窄屏是抽屉：选完会话就收起来，否则正文被挤成一条窄缝。
    if (isNarrow()) closeDrawer();
  } catch (err) { ui.notice('操作失败', err.message, 'err'); }
}

/// 停止会话：先二次确认——停掉后这条会话（含子会话）不再接受派发与唤醒，要「启用会话」才回到工作。
async function stopHistory(name) {
  const ok = await ui.confirmBox(
    '停止会话',
    '停止「' + name + '」（含它的子会话）？停止后不再接受派发与唤醒，输入区会收起；之后点「启用会话」可以接着用。',
    '停止会话'
  );
  if (!ok) return;
  try {
    await api('POST', commandUrl('control_session'), { session_id: name, action: 'stop' });
    await app.refreshSessionState(null);
    renderAll();
    ui.toast('ok', '已停止会话：' + name);
  } catch (err) { ui.notice('操作失败', err.message, 'err'); }
}
/// 归档：整棵子树从主列表收起，记录都在；不删数据，随时可「恢复归档」。
async function archiveHistory(name) { await app.archiveSession(name); }

/// 恢复归档：翻回 active，不唤醒；要能对话再点「启用会话」。
async function restoreHistory(name) { await app.restoreArchive(name); }

async function deleteHistory(name) {
  const sess = state.sessions.get(name);
  // 工作区绑的是**外部目录**：目录不归本产品，删会话不动那里的文件——先把"保留"说清。
  if (sess && sess.workspace_root) {
    const wsName = sess.workspace_name || sess.workspace_id || '';
    if (!(await ui.confirmBox('删除会话', '删除会话「' + name + '」？记录与版本库将被永久删除；工作区「' + wsName + '」绑的是外部目录 ' + sess.workspace_root + '，那里的文件保留，不会被删除。', '删除'))) return;
    try {
      await api('POST', '/api/history/' + encodeURIComponent(name) + '/delete', {});
      if (state.sessions.has(name)) {
        state.sessions.delete(name);
        if (state.activeSid === name) {
          const it = state.sessions.keys().next();
          state.activeSid = it.done ? null : it.value;
        }
      }
      await app.refreshSessionState(null);
      renderAll();
      ui.toast('ok', '已删除会话：' + name);
    } catch (err) { ui.notice('操作失败', err.message, 'err'); }
    return;
  }
  // 删除前如实交代工作区：会被一起删掉的产物先列出来（数量 + 字节），避免"以为只删记录"。
  // 一次 GET /files 拿到同一份清单与用量；拉不到（会话已不存在）就退回一步确认。
  let usage = null;
  try {
    const r = await api('GET', '/api/sessions/' + encodeURIComponent(name) + '/files');
    usage = (r && r.usage) || null;
  } catch (e) { usage = null; }
  if (usage && usage.files > 0) {
    const areas = [];
    if (usage.work && usage.work.files) {
      areas.push('· 共享区 work/：' + usage.work.files + ' 个文件（' + usage.work.bytes + ' 字节）');
    }
    for (const a of Object.keys(usage.agents || {})) {
      const u = usage.agents[a];
      if (u && u.files) areas.push('· 沙箱 ' + a + '/：' + u.files + ' 个文件（' + u.bytes + ' 字节）');
    }
    const wsName = (sess && (sess.workspace_name || sess.workspace_id)) || '';
    const text = '会话「' + name + '」的记录将被永久删除，它的工作区里还有 ' + usage.files +
      ' 个文件（共 ' + usage.bytes + ' 字节）：\n' + areas.join('\n') +
      '\n这些文件也会一起删掉（子会话一并删除）。' +
      (wsName ? '\n工作区「' + wsName + '」会保留（空工作区可以继续开会话）；删除工作区请用侧栏的「删除工作区」。' : '');
    if (!(await ui.confirmBox('删除会话与工作区文件', text, '一起删除'))) return;
  } else if (!(await ui.confirmBox('删除会话', '删除会话「' + name + '」？该会话的记录将被永久删除。', '删除'))) {
    return;
  }
  try {
    await api('POST', '/api/history/' + encodeURIComponent(name) + '/delete', {});
    if (state.sessions.has(name)) {
      state.sessions.delete(name);
      if (state.activeSid === name) {
        const it = state.sessions.keys().next();
        state.activeSid = it.done ? null : it.value;
      }
    }
    await app.refreshSessionState(null);
    renderAll();
    ui.toast('ok', '已删除会话：' + name);
  } catch (err) { ui.notice('操作失败', err.message, 'err'); }
}

/* 侧栏：只保留「被拒收模块」的如实提示（模块清单在「新建工作」向导里用）。 */
function renderSidebar() {
  const rejected = $('#rejected');
  if (rejected) rejected.textContent = (state.rejected || []).join('\n');
}

/* ---------- 侧栏：桌面收起为图标栏，移动端是抽屉 ---------- */
const RAIL_KEY = 'solomni.ui.sidebar';

function isNarrow() {
  try { return typeof g.matchMedia === 'function' && g.matchMedia('(max-width: 899px)').matches; }
  catch (e) { return false; }
}

function readRail() {
  try { return g.localStorage.getItem(RAIL_KEY) === 'rail'; } catch (e) { return false; }
}

function saveRail() {
  try { g.localStorage.setItem(RAIL_KEY, state.rail ? 'rail' : 'wide'); } catch (e) { /* 存不了就只留内存态 */ }
}

function applyRail(railed) {
  state.rail = !!railed;
  const sb = $('#sidebar');
  if (sb) { sb.className = 'sidebar' + (state.rail && !isNarrow() ? ' rail' : ''); if (state.rail) sb.style.width = ''; }
}

function openDrawer() {
  const sb = $('#sidebar'); if (sb) sb.classList.add('open');
  const mask = $('#drawer-mask'); if (mask) mask.classList.add('show');
  const btn = $('#btn-drawer'); if (btn) btn.setAttribute('aria-expanded', 'true');
}

function closeDrawer() {
  const sb = $('#sidebar'); if (sb) sb.classList.remove('open');
  const mask = $('#drawer-mask'); if (mask) mask.classList.remove('show');
  const btn = $('#btn-drawer'); if (btn) btn.setAttribute('aria-expanded', 'false');
}

function toggleSidebar() {
  if (isNarrow()) {
    const sb = $('#sidebar');
    if (sb && sb.classList.contains('open')) closeDrawer();
    else openDrawer();
    return;
  }
  applyRail(!state.rail);
  saveRail();
}

/// 侧栏的图标与底部设置按钮：HTML 只留骨架，图标从组件库 app/ui/icons.js 来。
function setupSidebar() {
  if (typeof ui === 'undefined') return;
  const foot = $('#btn-settings');
  if (foot && !(foot.children || []).length) {
    foot.appendChild(ui.icon('gear'));
    const label = doc.createElement('span');
    label.className = 'sidebar-action-label';
    label.textContent = '设置';
    foot.appendChild(label);
  }
  const rail = $('#sidebar-rail');
  if (rail && !(rail.children || []).length) {
    const expand = () => { applyRail(false); saveRail(); };
    rail.appendChild(ui.iconButton({ icon: 'folder-plus', label: '新建工作区', tip: '新建工作区', onClick: () => app.openWorkspaceWizard() }));
    rail.appendChild(ui.iconButton({ icon: 'clock', label: '会话历史', tip: '会话历史', onClick: expand }));
    rail.appendChild(ui.iconButton({ icon: 'gear', label: '设置', tip: '设置', onClick: () => app.openSettingsHub('generate') }));
    rail.appendChild(ui.iconButton({ icon: 'chevron', label: '展开侧栏', tip: '展开侧栏', onClick: expand }));
  }
  const newWs = $('#btn-new-workspace');
  if (newWs && !(newWs.children || []).length) newWs.appendChild(ui.icon('folder-plus'));
  ensureTabs();
  const closeBtn = $('#btn-drawer-close');
  if (closeBtn) {
    closeBtn.innerHTML = '';
    closeBtn.appendChild(ui.icon('close'));
    closeBtn.onclick = closeDrawer;
  }
  const collapseBtn = $('#btn-sidebar-collapse');
  if (collapseBtn) {
    collapseBtn.innerHTML = '';
    collapseBtn.appendChild(ui.icon('panel'));
    collapseBtn.onclick = toggleSidebar;
  }
  const drawer = $('#btn-drawer');
  if (drawer) {
    drawer.innerHTML = '';
    drawer.appendChild(ui.icon('panel'));
    drawer.onclick = toggleSidebar;
  }
  applyRail(readRail());
  if (typeof g !== 'undefined' && g.addEventListener) {
    g.addEventListener('resize', () => applyRail(state.rail));
  }
  // 侧栏宽拖拽（仅桌面非 rail）：持久化宽度，双击复位回令牌默认。
  const sb = $('#sidebar');
  const handle = $('#sidebar-splitter');
  if (sb && handle) {
    if (!state.rail) { const w = getLayout(g, 'sidebarW'); if (w) sb.style.width = w + 'px'; }
    attachSplitter({
      handle, orientation: 'vertical',
      get: () => getLayout(g, 'sidebarW') || 264,
      set: (px) => { if (!state.rail) sb.style.width = px + 'px'; setLayout(g, 'sidebarW', px); },
      min: 200, max: 480,
      reset: () => { sb.style.width = ''; setLayout(g, 'sidebarW', 264); },
    });
  }
}

/// 挂载：装配依赖并把本模块的入口交给组装点。
export function mount(root, deps) {
  ({ g, doc, state, api, ui, app } = deps);
  ({ fold, h, icon } = ui);
  Object.assign(root, { lampOf, historyMenu, renderHistory, warnIfSandboxUnavailable, hydrateHistory, openHistory, deleteHistory, renderSidebar, RAIL_KEY, isNarrow, readRail, saveRail, applyRail, openDrawer, closeDrawer, toggleSidebar, setupSidebar });
}
