/* 目的：debug 构建里的组件陈列页：令牌、组件、图标与转录状态，一处看全。
 * 管：只读渲染；按钮只触发本地浮层，不发任何 API。
 * 不管：产品页面本身；发行版不嵌入（见 build.rs 的 dev 目录规则）。
 * 联动：组件来自 app/ui/，样式来自 tokens.css / ui.css / style.css。 */

import { createDom } from '../app/core/dom.js';
import { createIcons, ICONS } from '../app/ui/icons.js';
import { createButtons } from '../app/ui/buttons.js';
import { createForms } from '../app/ui/forms.js';
import { createCallout } from '../app/ui/callout.js';
import { createOverlays } from '../app/ui/overlays.js';

const dom = createDom(window);
const { el } = dom;
const icons = createIcons(dom);
const { btn, busyButton, iconButton, statusChip } = createButtons(dom, icons);
const overlays = createOverlays(dom, icons);
const { fold, menu, toast, popover, detail } = overlays;
const { field, sectionTitle, textInput, numberInput, selectInput, checkbox, checkRow, radio, hint, emptyHint, chipGroup } = createForms(dom, overlays, icons);
const { callout } = createCallout(dom, icons, btn);

const root = document.querySelector('#gallery');

function section(title, note) {
  const s = el('section', 'gal-sec');
  s.appendChild(el('h2', '', title));
  if (note) s.appendChild(el('p', 'gal-note', note));
  root.appendChild(s);
  return s;
}

/* 色彩：只列语义令牌，值由 tokens.css 决定。 */
const colors = [
  ['surface-shell', '--color-surface-shell'], ['bg', '--color-bg'],
  ['surface', '--color-surface'], ['surface-2', '--color-surface-2'], ['surface-3', '--color-surface-3'],
  ['border', '--color-border'], ['border-strong', '--color-border-strong'],
  ['text', '--color-text'], ['text-dim', '--color-text-dim'],
  ['accent', '--color-accent'], ['accent-weak', '--color-accent-weak'],
  ['ok', '--color-ok'], ['ok-weak', '--color-ok-weak'],
  ['warn', '--color-warn'], ['warn-weak', '--color-warn-weak'],
  ['err', '--color-err'], ['err-weak', '--color-err-weak'],
];
{
  const s = section('色彩', '四档表面：外壳 → 纸面 → 抬起 → 浮层；surface-2 是抬起层的交互面。结构分区比照色面，线只留给控件与内容语义。');
  const grid = el('div', 'gal-swatches');
  for (const [name, v] of colors) {
    const box = el('div', 'gal-swatch');
    const chip = el('i');
    chip.style.background = 'var(' + v + ')';
    box.appendChild(chip);
    box.appendChild(el('span', '', name));
    grid.appendChild(box);
  }
  s.appendChild(grid);
}

/* 字号：5 档，正文 16。 */
{
  const s = section('字号阶梯', '12 只给等宽事实；中文正文最小 14。');
  const stack = el('div', 'gal-stack');
  for (const [v, label] of [['--fs-xs', 'xs 12 · 机器事实'], ['--fs-s', 's 14 · 辅助'],
    ['--fs-base', 'base 16 · 正文'], ['--fs-l', 'l 20 · 分区标题'], ['--fs-xl', 'xl 28 · 页面标题']]) {
    const p = el('div', '', label);
    p.style.fontSize = 'var(' + v + ')';
    stack.appendChild(p);
  }
  s.appendChild(stack);
}

/* 按钮与状态。 */
{
  const s = section('按钮', '主按钮只有一个；危险动作才用 danger。');
  const row = el('div', 'gal-row');
  row.appendChild(btn('普通'));
  row.appendChild(btn('主按钮', 'btn btn-primary'));
  row.appendChild(btn('幽灵', 'btn btn-ghost'));
  row.appendChild(btn('危险', 'btn btn-danger'));
  const off = btn('不可用'); off.disabled = true; row.appendChild(off);
  row.appendChild(iconButton({ icon: 'gear', label: '设置' }));
  const busy = btn('忙态');
  busy.onclick = () => { const release = busyButton(busy, '处理中…'); setTimeout(release, 1200); };
  row.appendChild(busy);
  row.appendChild(statusChip({ text: '工作区', hint: '点击查看' }));
  s.appendChild(row);
}

/* 表单。 */
{
  const s = section('表单', '标签与控件两列对齐；控件与按钮共用高度、圆角与 14px 界面字号。');
  s.appendChild(sectionTitle('分组标题', { detail: '整行抬起、比字段标签大一档；帮助图标仍在文字之前。' }));
  s.appendChild(field('工作名称', textInput('必填，会话落盘目录名')));
  s.appendChild(field('执行档位', selectInput([{ value: 'host', label: '本机档' }, { value: 'vm', label: '虚拟机档' }], 'host')));
  // 帮助图标在标签文字之前；单位跟在输入框后面，不写进标签括号。
  s.appendChild(numberInput('首响应超时', 300, 10, 3600, { unit: '秒', help: { detail: '等第一个响应的预算，不是整次流的总时长。' } }).wrap);
  s.appendChild(numberInput('可回收缓存总预算', 20, 0, 4096, { unit: 'GiB', help: { detail: '只约束可回收缓存，不约束会话与虚拟根。' } }).wrap);
  s.appendChild(field('压缩保留比例', textInput('15'), { lead: '字段说明也进帮助图标，不在控件下常显。', detail: '原理、影响范围与边界条件也在这里；帮助图标在标签前面。' }));
  const row = el('div', 'gal-row');
  row.appendChild(checkbox('流式传输', true).wrap);
  row.appendChild(checkRow('流式传输（开关行）', true, { detail: '左标签 + 右勾选，和字段同一两列几何。' }).wrap);
  row.appendChild(checkbox('启用全局周期回收', true, '', { detail: '关掉只停周期；构建前 headroom 始终启用。' }).wrap);
  const r = radio('本机档（脚本在宿主上跑）', true, 'gal-tier');
  row.appendChild(r.wrap);
  s.appendChild(row);
  s.appendChild(detail({
    lead: '独立说明块也可以带 lead。',
    detail: '原理、影响范围与边界条件收进帮助；安全与不可逆提示常显。',
    safety: '这条是安全提示，永远不折叠。',
  }));
  s.appendChild(hint('这是一条旁注。'));
  s.appendChild(callout({
    tone: 'warn', title: '缺少运行能力', text: '当前执行环境没有声明这些模块需要的能力：',
    items: [{ label: 'harvest', detail: '需要 python' }, { label: 'render', detail: '需要 node' }],
    note: '可安装运行包、换一个执行环境，或改用其它执行环境。',
    actions: [{ label: '去处理', onClick: () => {} }],
  }));
  s.appendChild(callout({ tone: 'error', title: '读取失败', text: '后端返回了错误，界面按原文展示。' }));
  s.appendChild(callout({ tone: 'info', title: '正在等待确认', text: '提示色只出现在图标与标题，正文仍保持纸面可读。' }));
  s.appendChild(callout({ tone: 'ok', title: '已保存', text: '成功状态同样以图标与标题区分，不铺整块绿色。' }));
  s.appendChild(emptyHint('（空态提示）'));
}

/* 只读枚举：统一用 chip 组，超过上限时保留头尾，中间省略。 */
{
  const s = section('只读 chip 组', '工具、模块、模型属性等枚举统一走 chip 组；最多显示 6 枚，超出时保留头尾，中间用省略 chip 承载完整列表。');
  s.appendChild(chipGroup(['shell', 'multi_node', 'filetools_read', 'filetools_list', 'filetools_grep', 'filetools_diff', 'filetools_write', 'filetools_edit', 'tool_help'], { label: '系统工具', max: 6 }));
  s.appendChild(chipGroup(['agent', 'harvest', 'indexer'], { label: '模块', max: 6 }));
  s.appendChild(chipGroup([], { label: '模块', emptyText: '（无模块）' }));
}

/* 浮层。 */
{
  const s = section('浮层', '菜单、提示与折叠共用第四档表面与阴影。');
  const row = el('div', 'gal-row');
  const menuBtn = btn('打开菜单');
  menuBtn.onclick = () => menu(menuBtn, [
    { label: '重命名', icon: 'pencil' },
    { label: '归档', icon: 'box' },
    { label: '删除', icon: 'close', danger: true },
    { label: '不可用项', disabled: true, reason: '这里说明为什么不可用。' },
  ]);
  row.appendChild(menuBtn);
  const toastBtn = btn('显示 toast');
  toastBtn.onclick = () => toast('ok', '已保存');
  row.appendChild(toastBtn);
  const popBtn = btn('打开小卡片');
  popBtn.onclick = () => {
    const box = el('div', 'gal-stack');
    box.appendChild(el('div', '', '锚定小卡片'));
    box.appendChild(el('div', 'cfg-hint', '点外面或按 Esc 关闭。'));
    popover(popBtn, box, { label: '小卡片' });
  };
  row.appendChild(popBtn);
  s.appendChild(row);
  s.appendChild(fold({ label: '折叠块', count: 3, body: el('div', 'cfg-hint', '折叠内容在这里。') }));
}

/* 图标。 */
{
  const s = section('图标', '全部内联 SVG，1.8 描边，随文字颜色。');
  const grid = el('div', 'gal-icons');
  for (const name of Object.keys(ICONS)) {
    const box = el('div', 'gal-icon');
    box.appendChild(icons.icon(name));
    box.appendChild(el('span', '', name));
    grid.appendChild(box);
  }
  s.appendChild(grid);
}

/* 转录状态：不画行首轨；提示与结论用表面块，普通行留在纸面上。 */
{
  const s = section('转录状态', '普通行不占背景；提示与结论用表面块，状态文字同时说明含义。');
  const box = el('div', 'gal-track');
  const line = (cls, text) => {
    const n = el('div', 'line ' + cls);
    n.appendChild(el('div', '', text));
    return n;
  };
  box.appendChild(line('', '普通行：保持同一阅读栏与字阶，没有行首色条。'));
  box.appendChild(line('sys notice', '系统提示：警示弱底块。'));
  box.appendChild(line('plan', '核心提问：冰青弱底块。'));
  box.appendChild(line('bad', '失败：错误弱底块，正文也说明发生了什么。'));
  s.appendChild(box);
}
