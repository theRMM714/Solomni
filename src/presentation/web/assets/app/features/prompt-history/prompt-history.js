/* 目的：提示词请求记录：按后端给出的有序 parts 展示最近发出去的请求（记录层已把历史折成 {{session_history}}）。
 * 管：列表 → 详情两层视图；按 kind 渲染工具声明 / 消息 / 未知块与截断标记的只读渲染；不决定块的存在与先后。
 * 不管：记录本身（后端 prompt_history 动作）、动作鉴权、路径与设置。
 * 联动：状态栏「工具」菜单与 /prompt_history 都调 app.openPromptHistory；入口由 main.js 装配。 */

import { promptHistoryCopy as copy } from './copy.js';

let doc, api, ui, app;
const commandUrl = (...a) => app.commandUrl(...a);

function el(tag, cls, text) {
  const n = doc.createElement(tag);
  if (cls) n.className = cls;
  if (text != null) n.textContent = text;
  return n;
}

function metaRow(label, value) {
  const row = el('div', 'prompt-meta-row');
  row.appendChild(el('span', 'prompt-meta-label', label));
  row.appendChild(el('span', 'prompt-meta-value', value));
  return row;
}

function sourceLabel(r) {
  if (r.source === 'core') return copy.sourceCore;
  if (r.source === 'member') return copy.sourceMember + (r.module ? ' · ' + r.module : '');
  return String(r.source || copy.sourceUnknown);
}

async function listView(box, onPick) {
  box.textContent = '';
  box.appendChild(el('div', 'wf-label', copy.reading));
  try {
    const r = await api('POST', commandUrl('prompt_history'), {});
    const reqs = r.requests || [];
    box.textContent = '';
    if (!r.limit) {
      box.appendChild(el('div', 'wf-label', copy.closed));
      return;
    }
    box.appendChild(el('div', 'wf-label', copy.listLead(r.limit)));
    if (!reqs.length) {
      box.appendChild(el('div', 'wf-hint', copy.empty));
      return;
    }
    for (const rec of reqs) {
      const row = el('button', 'prompt-row');
      row.type = 'button';
      const head = el('div', 'prompt-row-head');
      head.appendChild(el('span', 'prompt-seq', '#' + rec.seq));
      head.appendChild(el('span', 'prompt-time', app.timeAgo(rec.at)));
      head.appendChild(el('span', 'prompt-src', sourceLabel(rec)));
      if (rec.truncated) head.appendChild(el('span', 'prompt-flag', copy.truncatedFlag));
      row.appendChild(head);
      row.appendChild(el('div', 'prompt-model', rec.model || copy.noModel));
      row.onclick = () => onPick(rec.seq);
      box.appendChild(row);
    }
  } catch (e) {
    box.textContent = '';
    box.appendChild(el('div', 'wf-hint', copy.failure(e.message || String(e))));
  }
}

function messageBlock(m) {
  const box = el('div', 'prompt-msg');
  const role = m.role || '?';
  const tags = [role];
  if (m.answering) tags.push('回应 ' + m.answering);
  if (m.calls && m.calls.length) tags.push('工具调用 ' + m.calls.length);
  box.appendChild(el('div', 'prompt-role', tags.join(' · ')));
  for (const call of (m.calls || [])) {
    const callBox = el('div', 'prompt-call');
    callBox.appendChild(el('div', 'prompt-call-name', call.name + '  ' + call.id));
    callBox.appendChild(el('pre', 'tool-pre', call.args_json || ''));
    box.appendChild(callBox);
  }
  if (m.content != null && m.content !== '') {
    box.appendChild(el('pre', 'tool-pre', m.content));
  }
  return box;
}

function toolsBlock(tools) {
  const box = el('div', 'prompt-tools');
  box.appendChild(el('div', 'prompt-role', copy.toolsHead(tools.length)));
  for (const t of tools) {
    const item = doc.createElement('details');
    item.className = 'prompt-tool';
    const sum = doc.createElement('summary');
    sum.textContent = t.name + (t.description ? ' — ' + t.description.split('\n')[0] : '');
    item.appendChild(sum);
    item.appendChild(el('pre', 'tool-pre', JSON.stringify(t.parameters, null, 2)));
    box.appendChild(item);
  }
  return box;
}

/** 后端给出的有序 parts 里的一块；kind 决定渲染，顺序就是数组序（前端不重排）。 */
function partBlock(part) {
  if (part && part.kind === 'tools') return toolsBlock(part.tools || []);
  if (part && part.kind === 'message') return messageBlock(part.message || {});
  return unknownPartBlock(part);
}

/** 未知 kind 不静默丢：把原块按 JSON 显示出来，后端先加新种类也看得见。 */
function unknownPartBlock(part) {
  const box = el('div', 'prompt-msg prompt-part-unknown');
  box.appendChild(el('div', 'prompt-role', copy.unknownPart(part && part.kind)));
  const item = doc.createElement('details');
  item.className = 'prompt-tool';
  const sum = doc.createElement('summary');
  sum.textContent = copy.unknownPartSummary;
  item.appendChild(sum);
  item.appendChild(el('pre', 'tool-pre', JSON.stringify(part, null, 2)));
  box.appendChild(item);
  return box;
}

/** 顶部摘要的两个计数——与下面渲染同一份 parts。 */
function partStats(parts) {
  let messages = 0;
  let tools = 0;
  for (const part of parts || []) {
    if (part && part.kind === 'message') messages += 1;
    else if (part && part.kind === 'tools') tools += (part.tools || []).length;
  }
  return { messages, tools };
}

async function detailView(box, seq, back) {
  box.textContent = '';
  back.hidden = false;
  box.appendChild(el('div', 'wf-label', copy.readingSeq(seq)));
  try {
    const r = await api('POST', commandUrl('prompt_history'), { seq });
    box.textContent = '';
    const meta = el('div', 'prompt-meta');
    meta.appendChild(metaRow(copy.labels.seq, '#' + r.seq));
    meta.appendChild(metaRow(copy.labels.time, new Date(Number(r.at) * 1000).toLocaleString()));
    meta.appendChild(metaRow(copy.labels.source, sourceLabel(r)));
    meta.appendChild(metaRow(copy.labels.model, r.model || copy.noModelShort));
    const parts = r.parts || [];
    const stats = partStats(parts);
    meta.appendChild(metaRow(copy.labels.messages, String(stats.messages)));
    meta.appendChild(metaRow(copy.labels.tools, String(stats.tools) + ' 条'));
    if (r.truncated) meta.appendChild(el('div', 'prompt-warn', copy.truncatedWarn));
    box.appendChild(meta);
    // 块的存在与先后由后端 parts 决定：这里只按数组序逐块渲染，新增 kind 也不改这里的排序。
    for (const part of parts) box.appendChild(partBlock(part));
  } catch (e) {
    box.textContent = '';
    box.appendChild(el('div', 'wf-hint', copy.failure(e.message || String(e))));
  }
}

/** 打开请求记录：先列表；点一条进详情，可返回。 */
function openPromptHistory() {
  ui.openModalLayer(copy.title, (c) => {
    const bar = el('div', 'prompt-bar');
    const back = el('button', 'btn', copy.back);
    back.type = 'button';
    back.hidden = true;
    bar.appendChild(back);
    c.body.appendChild(ui.detail(copy.detail));
    c.body.appendChild(bar);
    const box = el('div', 'prompt-history');
    c.body.appendChild(box);
    const showList = () => { back.hidden = true; listView(box, showDetail); };
    const showDetail = (seq) => detailView(box, seq, back);
    back.onclick = showList;
    showList();
  }, true);
}

/** 挂载：把入口交给装配点。 */
export function mount(root, deps) {
  ({ doc, api, ui, app } = deps);
  Object.assign(root, { openPromptHistory });
}
