/* 目的：定稿的「一轮」气泡（正文 / 思维链 / 工具组）、包住它们的「回合」容器，与只追加的增量渲染。
 * 管：buildTurn / appendFinalRow / placePart / renderDone，回合的建、挂、折叠（openLoop / applyLoop / syncLoops / syncLoopHead），
 *   以及 DOM 归属（boxes.owner 等）。
 * 不管：不吸收事件、不做整帧策略、不处理裁决卡、不管滚动锁存与浮标（见 ./events.js、./cards.js、./stream.js）。
 * 联动：行部件来自 ./parts.js，纯映射来自 ./model.js；外层 #stream 滚回合、展开回合的 .loop-body 限高内滚（见 ./stream.js 与 style.css）。 */

import { boxes } from './dom.js';
import { turnWorthy, turnKey, turnText, turnReasoning, loopStarts, bodyPart, loopsOf } from './model.js';
import { lineBlock, appendBody, foldBind, toolDetail, toolCard, reasoningBlock, forkButton, flushScroll, sessionNote } from './parts.js';
import { transcriptCopy } from './copy.js';

let g, doc, state, ui, app;

/* 转录 DOM：定稿容器 + 流式容器（都挂在 #stream 下）。
 * 定稿容器只在"整帧重建"时重建；流式容器在 delta / tool_call 路径上只做**增量 append**，
 * 已有节点绝不重建——<details> 的开关、<pre> 的滚动条、正在拖的滚动位置都不会被打断。 */
/* 定稿渲染分两层：
 *   回合（section.loop）= 一次触发到收尾（用户发言 / 派发行 / 讨论轮次行开启，直到下一行触发）；
 *   轮（article.turn）= 一次模型回复（同 reply 的正文 / 思维链 / 工具行）。
 * 回合是折叠与内层滚动的单位：外层 #stream 滚回合，展开回合的 .loop-body 限高内滚（折叠时按自然高度不内滚）；
 *   折叠只留回合头 + 该回合最后一条助手正文。
 * 增量：按**行对象**对账，只处理 s.lines 里还没渲染过的尾部；同一 reply 的后续行只重建这一轮（折叠状态按 key 恢复）；
 *   尾部有变动（占位行被权威行替换）就从第一个受影响的回合起重画，前面的回合一个节点不动。
 * 整帧重建只发生在：切会话、重置快照、思维链开关、会话说明变化、显式置位的 forceFull。 */

/// 一轮气泡：身份 / 思维链 / 正文 / 工具组；思维链与工具组各自折叠，整轮可折叠。
function buildTurn(group, s) {
  const parts = group.parts;
  const tools = parts.filter((p) => p.cls === 'tool');
  const msgs = parts.filter((p) => p.cls !== 'tool');
  const head = msgs[0] || parts[0];
  const text = turnText(parts);
  const reasoning = turnReasoning(parts);
  if (!reasoning && !text.trim() && !tools.length) return null;
  const key = turnKey(group);
  const el = doc.createElement('article');
  el.className = 'turn' + (head.cls === 'ok' ? ' ok' : '');
  el.dataset.reply = String(group.reply || '');

  const headEl = doc.createElement('div');
  headEl.className = 'turn-head';
  const who = doc.createElement('span');
  who.className = 'turn-who';
  who.textContent = head.who || head.speaker || '';
  headEl.appendChild(who);
  if (tools.length) {
    const failed = tools.filter((p) => p.tool && !p.tool.ok).length;
    const cnt = doc.createElement('span');
    cnt.className = 'turn-count';
    cnt.textContent = '工具 ' + tools.length + (failed ? ' · ' + failed + ' 失败' : '');
    headEl.appendChild(cnt);
  }
  const preview = doc.createElement('span');
  preview.className = 'turn-preview';
  preview.textContent = text.replace(/\s+/g, ' ').slice(0, 64);
  headEl.appendChild(preview);
  const toggle = ui.iconButton({ icon: 'chevron', label: '折叠这一轮', tip: '', cls: 'turn-toggle' });
  headEl.appendChild(toggle);
  el.appendChild(headEl);

  const body = doc.createElement('div');
  body.className = 'turn-body';
  if (reasoning && state.settings.show_reasoning) {
    body.appendChild(reasoningBlock(reasoning, s, key + ':cot'));
  }
  if (text.trim()) {
    const t = doc.createElement('div');
    t.className = 'turn-text';
    appendBody(t, text);
    body.appendChild(t);
  }
  // 原文是**回复级事实**：一条回复只显示一次；原生模式与可见正文相同，不重复。
  const raw = parts.map((p) => p.raw).find((x) => typeof x === 'string' && x.trim()) || '';
  if (raw.trim() && raw.trim() !== text.trim()) {
    body.appendChild(toolDetail('原文', raw, s, key + ':raw', true));
  }
  if (tools.length) {
    const groupEl = doc.createElement('details');
    groupEl.className = 'fold turn-tools';
    foldBind(s, key + ':tools', groupEl);
    const failed = tools.filter((p) => p.tool && !p.tool.ok).length;
    const sum = doc.createElement('summary');
    sum.textContent = '工具调用 · ' + tools.length + (failed ? '（' + failed + ' 失败）' : '');
    groupEl.appendChild(sum);
    const list = doc.createElement('div');
    list.className = 'tool-list';
    for (const p of tools) list.appendChild(toolCard(p.tool, s, 'T' + p.id, ''));
    groupEl.appendChild(list);
    body.appendChild(groupEl);
  }
  el.appendChild(body);

  const foot = doc.createElement('div');
  foot.className = 'turn-foot';
  if (head.verb === 'agree' && head.speaker) {
    const w = ui.iconButton({ icon: 'close', label: '撤回同意', tip: '', cls: 'line-act' });
    w.dataset.tip = '让该 agent 本轮不再算同意';
    w.onclick = () => app.withdrawAgree(head.speaker);
    foot.appendChild(w);
  }
  if (foot.children.length) el.appendChild(foot);

  const openKey = key + ':turn';
  const closed = !!(s.fold && s.fold[openKey] === false);
  if (closed) {
    body.classList.add('hidden');
    el.classList.add('collapsed');
  }
  toggle.setAttribute('aria-expanded', String(!closed));
  toggle.onclick = () => {
    const closeNow = !body.classList.contains('hidden');
    body.classList[closeNow ? 'add' : 'remove']('hidden');
    el.classList[closeNow ? 'add' : 'remove']('collapsed');
    s.fold = s.fold || {};
    s.fold[openKey] = !closeNow;
    toggle.setAttribute('aria-expanded', String(!closeNow));
  };
  return { node: el, reply: group.reply, parts, key };
}

/* ---------- 回合：一次触发到收尾 ----------
 * 结构：section.loop
 *          div.loop-head（chevron + 谁 + 次数 + 折叠时的末条预览）
 *          div.loop-body（这一回合的全部行与气泡；展开时限高内滚，折叠时按自然高度）
 * 折叠只把**子节点**挂 .hidden，回合头永远在；未写过折叠状态的回合里，
 *   最新那个展开、其余折叠（打开历史会话就只剩各回合的头与末条）。 */

/// 回合键取起行的 id：会话内稳定，"只追加"的渲染顺序不变，折叠状态刷新多少次都对得上。
/// head 可能是起行本身（追加路径），也可能是 loopsOf 切好的回合组（整帧路径，键已算好）。
function openLoop(head, s) {
  const key = head.key || 'L' + (typeof head.id === 'number' ? head.id : 'P' + boxes.loops.length);
  const el = doc.createElement('section');
  el.className = 'loop';
  el.dataset.key = key;

  const headEl = doc.createElement('div');
  headEl.className = 'loop-head';
  const toggle = ui.iconButton({ icon: 'chevron', label: transcriptCopy.loopFold, tip: '', cls: 'loop-toggle' });
  const who = doc.createElement('span');
  who.className = 'loop-who';
  who.textContent = head.who || head.speaker || '';
  const meta = doc.createElement('span');
  meta.className = 'loop-meta';
  const preview = doc.createElement('span');
  preview.className = 'loop-preview';
  headEl.appendChild(toggle);
  headEl.appendChild(who);
  headEl.appendChild(preview);
  headEl.appendChild(meta);

  const body = doc.createElement('div');
  body.className = 'loop-body';

  el.appendChild(headEl);
  el.appendChild(body);

  const lp = {
    key, node: el, head: headEl, toggle, who, meta, preview, body,
    parts: [], replies: new Set(), tools: 0, tail: null, open: true,
  };
  toggle.onclick = () => setLoopOpen(lp, s);
  boxes.loops.push(lp);
  boxes.done.appendChild(el);
  boxes.doneState.loop = lp;
  boxes.doneState.last = null;
  return lp;
}

/// 这些子节点里，折叠时要挑一个留在外面：正在生成的最后一块优先，其次是定稿的末条助手正文。
function tailNodeOf(lp) {
  if (boxes.live && boxes.live.parentNode === lp.body) {
    const live = boxes.live.children;
    for (let i = live.length - 1; i >= 0; i -= 1) {
      const n = live[i];
      if (!(n.classList && n.classList.contains('empty'))) return n;
    }
  }
  return lp.tail || null;
}

/// 折叠时真正要显隐的节点：流式容器是 display:contents，得逐个看它里面的块；
/// 打字指示不参与（它的显隐另有规矩）。
function contentNodes(lp) {
  const out = [];
  for (const c of lp.body.children) {
    if (boxes.live && c === boxes.live) {
      for (const n of c.children) out.push(n);
      continue;
    }
    if (boxes.typing && c === boxes.typing) continue;
    out.push(c);
  }
  return out;
}

/// 折叠 / 展开一个回合：状态按 key 记在会话上，下次整帧重建照样恢复。
function setLoopOpen(lp, s) {
  s.fold = s.fold || {};
  s.fold[lp.key + ':loop'] = !lp.open;
  applyLoop(lp, s, false);
}

/// 按会话状态定这一回合开还是合：写过的以状态为准，没写过的只有最新回合展开。
function applyLoop(lp, s, isNewest) {
  const stored = s.fold ? s.fold[lp.key + ':loop'] : undefined;
  const open = stored === undefined ? !!isNewest : stored !== false;
  lp.open = open;
  lp.node.classList[open ? 'remove' : 'add']('collapsed');
  lp.toggle.setAttribute('aria-expanded', String(open));
  lp.toggle.dataset.tip = open ? transcriptCopy.loopFold : transcriptCopy.loopUnfold;
  // 展开就全露；折叠只留末条（没有末条可留时整块收起来——末条是工具卡等中间产物）。
  const keep = open ? null : tailNodeOf(lp);
  for (const n of contentNodes(lp)) {
    const show = open || (keep !== null && n === keep);
    n.classList[show ? 'remove' : 'add']('hidden');
  }
}

/// 折叠状态下给头行补一句**这一回合从哪儿开始**（触发行的正文），展开时由 CSS 收起。
/// 为什么取起行而不是末条：折叠后末条助手正文本来就留在外面，再预览一遍就是同一句话说两次；
/// 起行才是"这一回合在干什么"的唯一线索。
function syncLoopHead(lp) {
  const bits = [];
  if (lp.replies.size) bits.push(lp.replies.size + ' ' + transcriptCopy.loopReplies);
  if (lp.tools) bits.push(lp.tools + ' ' + transcriptCopy.loopTools);
  lp.meta.textContent = bits.join(' · ');
  let text = '';
  for (const p of lp.parts) {
    const t = String(p.text == null ? '' : p.text).trim();
    if (t) { text = t; break; }
  }
  lp.preview.textContent = text.replace(/\s+/g, ' ').slice(0, 64);
}

/// 定稿内容进回合体：必须排在流式块 / 打字指示之前——它们才是这一回合的尾巴。
function insertInLoop(lp, node) {
  let tail = null;
  for (const n of [boxes.live, boxes.typing]) {
    if (n && n.parentNode === lp.body) { tail = n; break; }
  }
  if (tail && lp.body.insertBefore) lp.body.insertBefore(node, tail);
  else lp.body.appendChild(node);
}

/// 流式块与打字指示跟着"当前回合"走：新回合开始时把它们搬进新回合体。
function adoptTail(lp) {
  if (!lp) return;
  // 打字指示永远排在流式块之后：先搬流式块，再搬打字指示。
  if (boxes.live && boxes.live.parentNode !== lp.body) lp.body.appendChild(boxes.live);
  if (boxes.typing && boxes.typing.parentNode !== lp.body) lp.body.appendChild(boxes.typing);
}

function appendFinalRow(l, s, lp) {
  const bodyless = !String(l.text == null ? '' : l.text).trim();
  if (bodyless && !l.reasoning) return;
  const built = lineBlock(l, s, 'L' + l.id, false);
  const fb = typeof l.id === 'number' ? forkButton(l.id, s) : null;
  if (fb) built.node.appendChild(fb);
  insertInLoop(lp, built.node);
}

/// 一行进当前回合：触发新回合、非轮行、同一回复的后续行、新的一轮，四种走向都在这里。
function placePart(l, s) {
  let lp = boxes.doneState.loop;
  if (!lp || (loopStarts(l) && lp.parts.length)) lp = openLoop(l, s);
  lp.parts.push(l);
  if (l.cls === 'tool') lp.tools += 1;
  else if (l.reply) lp.replies.add(l.reply);
  syncLoopHead(lp);
  if (!turnWorthy(l)) {
    // 非轮行（用户 / 系统 / 轮次 / 压缩）：自成一行的节点，且打断"同一回复"的归组。
    boxes.doneState.last = null;
    lp.tail = null;
    appendFinalRow(l, s, lp);
    return;
  }
  const reply = l.reply || 0;
  const last = boxes.doneState.last;
  if (last && reply && last.reply === reply) {
    // 同一次回复的后续行（典型是工具行）：只重建这一轮，节点替换，折叠状态按 key 恢复。
    const parts = last.parts.concat([l]);
    const fresh = buildTurn({ kind: 'turn', reply, parts, id: parts[0].id }, s);
    if (!fresh) return;
    if (last.node.parentNode && last.node.parentNode.replaceChild) {
      last.node.parentNode.replaceChild(fresh.node, last.node);
    } else {
      lp.body.removeChild(last.node);
      insertInLoop(lp, fresh.node);
    }
    boxes.doneState.last = fresh;
    lp.tail = bodyPart(l) ? fresh.node : null;
    return;
  }
  const turn = buildTurn({ kind: 'turn', reply, parts: [l], id: l.id }, s);
  if (!turn) return;
  insertInLoop(lp, turn.node);
  boxes.doneState.last = turn;
  lp.tail = bodyPart(l) ? turn.node : null;
}

/// 第 common 个已渲染行起有了变动（典型是占位行被权威行替换）：从它所在的回合起，回合整体拿掉重画。
/// 为什么整回合拿掉：回合按起行切分，起行一换，其后各行的归属跟着变，按新行序重新落位才与 loopsOf 的切分一致；
///   前面的回合一个节点都不动。
/// 流式块与打字指示先搬回留下的最后一个回合（搬节点不重建，流式里的滚动位置不丢）；没有可留的回合时由收尾的 adoptTail 接走。
/// 返回重画的起点：保留下来仍然有效的已渲染行数。
function cutLoopsFrom(common) {
  let keep = 0;
  let seen = 0;
  for (const lp of boxes.loops) {
    if (seen + lp.parts.length > common) break;
    seen += lp.parts.length;
    keep += 1;
  }
  if (keep) adoptTail(boxes.loops[keep - 1]);
  for (const lp of boxes.loops.slice(keep)) boxes.done.removeChild(lp.node);
  boxes.loops.length = keep;
  boxes.doneState.loop = keep ? boxes.loops[keep - 1] : null;
  boxes.doneState.last = null;
  boxes.doneState.rendered.length = seen;
  return seen;
}

/// 画定稿行。返回 true 表示这一步把定稿容器整帧重建了（调用方据此恢复外层与各内层滚动位置）。
/// 追加路径与 s.lines 按**行对象**对账：已画过的行（doneState.rendered）必须仍是会话行的前缀；
/// 前缀之后有变动（占位行被权威行替换、行被删改）就从第一个受影响的回合起重画，整帧只留给上面列的场合。
function renderDone(s, full) {
  if (!boxes.done) return false;
  const note = sessionNote(s);
  const noteText = note ? note.textContent : '';
  const show = !!state.settings.show_reasoning;
  // rendered 与 owner 只在整帧重建时一起写：owner 对得上，rendered 就一定在。
  const rendered = boxes.doneState.rendered;
  let common = 0;
  let bad = full || !!s.forceFull || boxes.doneState.owner !== s.sid
    || boxes.doneState.show !== show || boxes.doneState.note !== noteText;
  if (!bad) {
    while (common < rendered.length && s.lines[common] === rendered[common]) common += 1;
    if (common < rendered.length) common = cutLoopsFrom(common);
  }
  let rebuilt = false;
  if (bad) {
    s.forceFull = false;
    boxes.done.innerHTML = '';
    boxes.loops = [];
    boxes.doneState = { owner: s.sid, count: 0, show, note: noteText, last: null, loop: null, rendered: [] };
    if (note) boxes.done.appendChild(note);
    // 整帧：按回合一次画完（键取自触发行的 id，折叠状态按它恢复；#stream 的滚动位置由调用方恢复）。
    for (const lp of loopsOf(s.lines)) {
      const handle = openLoop(lp, s);
      // placePart 逐行落位时已经把"末条助手正文"记在回合上（末行不是正文就是 null），这里不再重算。
      for (const p of lp.parts) placePart(p, s);
      syncLoopHead(handle);
    }
    boxes.doneState.rendered = s.lines.slice();
    rebuilt = true;
  } else {
    for (const l of s.lines.slice(common)) { placePart(l, s); rendered.push(l); }
  }
  boxes.doneState.count = boxes.doneState.rendered.length;
  adoptTail(boxes.doneState.loop);
  flushScroll(s);
  return rebuilt;
}

/// 每帧收尾：最新回合之外一律按"没写过就折叠"，最新回合按"没写过就展开"。
function syncLoops(s) {
  const newest = boxes.loops.length ? boxes.loops[boxes.loops.length - 1] : null;
  for (const lp of boxes.loops) applyLoop(lp, s, lp === newest);
}

export { buildTurn, appendFinalRow, placePart, renderDone, syncLoops };

/// 挂载：装配依赖并把本模块的入口交给组装点。
export function mount(root, deps) {
  ({ g, doc, state, ui, app } = deps);
  Object.assign(root, { buildTurn, appendFinalRow, placePart, renderDone, syncLoops });
}
