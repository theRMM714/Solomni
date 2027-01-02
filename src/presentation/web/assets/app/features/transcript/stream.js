/* 目的：流式区（打字指示、实时块、按块增量重画）、整帧重建入口 renderStream，以及双滚动的跟随锁存与浮标。
 * 管：buildStreamBoxes / updateLiveGroup / renderLive / renderStream / 合并渲染节拍（scheduleLiveTick）/
 *   双滚动跟随锁存（boxes.follow = 外层 #stream 在底 && 最新回合 .loop-body 在底）与全局唯一的「回到底部」浮标（boxes.jump）。
 * 不管：不定义行的长相（./parts.js）、不定义气泡与回合（./turn.js）、不决定整帧时机（./page.js）、
 *   跟随判定的边界（./scroll.js 的纯函数）、Markdown 块的切分（md.js 的 createBlockStream）。
 * 联动：裁决门要整帧重画时经 app.renderGate 晚绑定，避免与本模块互相 import；
 *   外层 #stream 滚回合；展开回合的 .loop-body 限高内滚（到顶/底后由原生链式滚动交给 #stream）。
 *   滚动监听挂在 #stream 上，以 capture 委托接收外层与子滚动盒的 scroll（scroll 不冒泡），只挂一次；
 *   浮标挂容器末尾，整帧重建时随容器一起重建；
 *   流式正文按块落位：只重算最后一个可能未闭合的块，已闭合块的节点不再动。 */

import { mdBox, mdBlockNode, mdBlockFill, toolCard, reasoningBlock, flushScroll } from './parts.js';
import { renderDone, syncLoops } from './turn.js';
import { boxes } from './dom.js';
import { transcriptCopy } from './copy.js';
import { followAfterScroll, scrollTopFrom } from './scroll.js';

let g, doc, state, ui, app;

/// 选择器简写：模块内的 DOM 查找一律走注入的 doc。
const $ = (sel) => doc.querySelector(sel);

/// 打字指示器只有一个，靠 class 显隐；不参与流的 append 顺序。
/// 返回这一帧显隐是否变了（变了才算有新内容要跟随）。
function syncTyping(s) {
  if (!boxes.typing) return;
  const live = s.live || [];
  const hasLive = live.some((b) => b.kind === 'tool' || (b.segments && b.segments.length));
  const busy = app.isBusy(s);
  const label = s.working ? '正在工作：' + s.working : '正在工作…';
  if (boxes.typing.textContent !== label) boxes.typing.textContent = label;
  const cls = busy && !hasLive ? 'typing' : 'typing hidden';
  if (boxes.typing.className === cls) return false;
  boxes.typing.className = cls;
  return true;
}

/* 双滚动跟随锁存：外层 #stream 在底 && 最新回合 .loop-body 在底才算跟随。
 * 锁存只由 #stream 的 scroll capture 事件与「回到底部」动作推进；渲染路径只认锁存，不能每帧再按"距底多近"重判——
 * 容差以内的轻微上滚会被下一帧立刻吃掉，用户就永远逃不出底部（边界算法见 ./scroll.js）。 */
function isFollow() { return boxes.follow !== false; }
function setFollow(v) { boxes.follow = !!v; }

/// 最新回合（当前回合）的句柄；空会话 / 还没有回合时为 null。
function newestLoop() { return boxes.loops.length ? boxes.loops[boxes.loops.length - 1] : null; }
/// 最新回合的内层滚动盒；空会话 / 还没有回合时为 null。
function newestBody() { const lp = newestLoop(); return lp && lp.body ? lp.body : null; }

/// 贴底：跟随态下的增量与整帧重建都只经这里写滚动位置——外层与最新回合内层一起到底。
function scrollToBottom() {
  const box = $('#stream');
  if (!box) return;
  const h = box.scrollHeight;
  if (typeof h === 'number') box.scrollTop = h;
  const inner = newestBody();
  if (inner && typeof inner.scrollHeight === 'number') inner.scrollTop = inner.scrollHeight;
}

/// 浮标显隐：不跟随才出现；只有不跟随期间真来了新内容才点亮「新消息」，回到底部即清。
function syncJump(fresh) {
  const btn = boxes.jump;
  if (!btn) return;
  if (isFollow()) { btn.classList.add('hidden'); btn.classList.remove('fresh'); return; }
  btn.classList.remove('hidden');
  if (fresh) btn.classList.add('fresh');
}

/// 回到底部：同一把锁存，所以之后的流式增量会继续跟随。
function jumpToBottom() {
  setFollow(true);
  scrollToBottom();
  syncJump(false);
}

/// #stream 的 scroll capture 事件是锁存的唯一来源：外层与最新回合内层都经这里；其它后代（旧回合内层、<pre>）不参与。
/// 程序写入 scrollTop 也会触发，回到底部时自然恢复跟随。
function onStreamScroll(event) {
  const box = $('#stream');
  if (!box) return;
  const inner = newestBody();
  const target = event && event.target;
  if (target && target !== box && target !== inner) return;
  const was = isFollow();
  setFollow(followAfterScroll(box, inner));
  if (was !== isFollow()) syncJump(false);
}

/// 全局唯一的浮标：挂在 #stream 末尾，sticky 贴视口底；整帧重建时随容器一起重建。
function makeJump() {
  const btn = doc.createElement('button');
  btn.type = 'button';
  btn.className = 'jump-bottom hidden';
  btn.dataset.tip = transcriptCopy.jumpBottom;
  btn.setAttribute('aria-label', transcriptCopy.jumpBottom);
  btn.appendChild(ui.icon('chevron'));
  const fresh = doc.createElement('span');
  fresh.className = 'jump-fresh';
  fresh.textContent = transcriptCopy.jumpFresh;
  btn.appendChild(fresh);
  btn.addEventListener('click', jumpToBottom);
  return btn;
}

/// 建立两个容器 + 打字指示器 + 浮标（整帧重建时调用）。浮标是全局唯一的那一个。
function buildStreamBoxes(sid) {
  const box = $('#stream');
  box.innerHTML = '';
  boxes.done = doc.createElement('div'); boxes.done.className = 'stream-done';
  boxes.live = doc.createElement('div'); boxes.live.className = 'stream-live';
  boxes.typing = doc.createElement('div'); boxes.typing.className = 'typing hidden'; boxes.typing.textContent = 'agent 工作中';
  boxes.jump = makeJump();
  box.appendChild(boxes.done); box.appendChild(boxes.live); box.appendChild(boxes.typing); box.appendChild(boxes.jump);
  // 滚动容器本身不随整帧重建，scroll 监听只挂一次；capture 委托收外层与子滚动盒（scroll 不冒泡）。
  if (!boxes.scrollBound && box.addEventListener) {
    box.addEventListener('scroll', onStreamScroll, { passive: true, capture: true });
    boxes.scrollBound = true;
  }
  boxes.owner = sid;
  boxes.loops = [];
  boxes.doneState.loop = null;
}

/// 流式块：只做增量——块不存在就建节点，内容只在既有节点上更新，绝不重建。
/// **一个块最多一个思维链折叠 + 一段正文**（与定稿后的行同形）：模型会把"思维链/正文"交替吐出来，
/// 若按到达片段各建节点，流式期间就会冒出两个「思维链」、正文被切成好几段。
/// 流式 tool 块的键 = 已有权威 tool 行数 + 它在 live 里的 tool 块序号 → 与定稿后的权威行同键。
function liveTurnNode(owner) {
  const el = doc.createElement('article');
  el.className = 'turn live';
  const head = doc.createElement('div');
  head.className = 'turn-head';
  const who = doc.createElement('span');
  who.className = 'turn-who';
  who.textContent = (owner && owner.speaker) || (owner && owner.tool && owner.tool.speaker) || '';
  head.appendChild(who);
  el.appendChild(head);
  const body = doc.createElement('div');
  body.className = 'turn-body';
  el.appendChild(body);
  return { node: el, body, cot: null, textWrap: null, text: null, textValue: '', stream: null, textDone: 0, tail: null, tailTag: '', tailKey: '', tools: null, toolList: null, toolSummary: '' };
}

/// 流式正文按块落位：游标只重算最后一个可能未闭合的块，已闭合的块追加进 .md 后不再动。
/// 上一帧的尾块从它的起始行重算：块型不变时就地重填（只改它自己的属性与内部 HTML），这一帧闭合了就留在原位、
/// 尾块另建；块型变了（如段落行后补上表格分隔行）才换节点。
function renderLiveText(ui, txt) {
  const r = ui.stream.update(txt);
  const keyOf = (b) => b.tag + ':' + (b.start || 0) + ':' + b.html;
  if (r.blocks.length < ui.textDone) { ui.text.innerHTML = ''; ui.textDone = 0; ui.tail = null; ui.tailTag = ''; ui.tailKey = ''; }
  let i = ui.textDone;
  if (ui.tail) {
    const closed = i < r.blocks.length;
    const again = closed ? r.blocks[i] : r.tail;
    if (again && again.tag === ui.tailTag) {
      if (ui.tailKey !== keyOf(again)) { mdBlockFill(ui.tail, again); ui.tailKey = keyOf(again); }
      if (!closed) return;
      ui.tail = null; ui.tailTag = ''; ui.tailKey = '';
      i += 1;
    } else {
      ui.text.removeChild(ui.tail);
      ui.tail = null; ui.tailTag = ''; ui.tailKey = '';
    }
  }
  for (; i < r.blocks.length; i += 1) ui.text.appendChild(mdBlockNode(r.blocks[i]));
  ui.textDone = r.blocks.length;
  const tail = r.tail;
  if (!tail) return;
  ui.tail = mdBlockNode(tail);
  ui.tailTag = tail.tag;
  ui.tailKey = keyOf(tail);
  ui.text.appendChild(ui.tail);
}

/// 返回 { content, shape }：content = 这一帧往节点里写了新内容（要跟随贴底）；
/// shape = 流式容器的形状变了（新建块节点或空块显隐翻转），./turn.js 的 syncLoops 据此才需要重算折叠态的留白。
function updateLiveGroup(grp, gi, s, showCot, streaming) {
  const ui = grp.ui;
  const segs = (grp.msg && grp.msg.segments) || [];
  let content = false;
  let shape = false;
  let cot = '';
  let txt = '';
  for (const seg of segs) {
    const t = String(seg.text == null ? '' : seg.text);
    if (!t) continue;
    if (seg.kind === 'reasoning') cot += t;
    else txt += t;
  }
  if (showCot && cot) {
    if (!ui.cot) {
      const node = reasoningBlock(cot, s, (grp.msg && grp.msg.key) || ('V' + gi));
      if (ui.textWrap) ui.body.insertBefore(node, ui.textWrap);
      else ui.body.appendChild(node);
      ui.cot = { node, text: cot };
      content = true;
    } else if (ui.cot.text !== cot) {
      const body = ui.cot.node.children && ui.cot.node.children[1];
      if (body) body.textContent = cot;
      ui.cot.text = cot;
      content = true;
    }
  }
  if (txt) {
    if (!ui.textWrap) {
      ui.textWrap = doc.createElement('div');
      ui.textWrap.className = 'turn-text';
      ui.body.appendChild(ui.textWrap);
      ui.text = mdBox();
      ui.textWrap.appendChild(ui.text);
      if (typeof g.createBlockStream === 'function') ui.stream = g.createBlockStream();
      ui.textValue = '';
    }
    // 正文变了才重填（尾块就地、闭合块追加）并算作新内容；没变的帧不碰正文节点。
    if (ui.textValue !== txt) {
      if (ui.stream) renderLiveText(ui, txt);
      else ui.text.textContent = txt;
      ui.textValue = txt;
      content = true;
    }
  }
  if (grp.tools.length) {
    if (!ui.tools) {
      ui.tools = doc.createElement('details');
      ui.tools.className = 'fold turn-tools';
      const sum = doc.createElement('summary');
      ui.tools.appendChild(sum);
      ui.toolList = doc.createElement('div');
      ui.toolList.className = 'tool-list';
      ui.tools.appendChild(ui.toolList);
      ui.body.appendChild(ui.tools);
      content = true;
    }
    const failed = grp.tools.filter((tb) => tb.tool && !tb.tool.ok).length;
    const summary = '工具调用 · ' + grp.tools.length + (failed ? '（' + failed + ' 失败）' : '');
    if (ui.toolSummary !== summary) { ui.tools.children[0].textContent = summary; ui.toolSummary = summary; }
    for (const tb of grp.tools) {
      if (tb._node) continue;
      tb._node = toolCard(tb.tool, s, 'LT' + gi + '-' + grp.tools.indexOf(tb), '');
      ui.toolList.appendChild(tb._node);
      content = true;
    }
  }
  const visible = (showCot && !!cot) || !!txt || grp.tools.length > 0;
  const cls = 'turn live' + (visible ? '' : ' empty') + (streaming && visible ? ' streaming' : '');
  if (ui.node.className !== cls) {
    const wasVisible = ui.node.className.indexOf('empty') < 0;
    ui.node.className = cls;
    if (wasVisible !== visible) shape = true;
  }
  return { content: content, shape: shape };
}

/// 流式块按"一次回复"分组：消息 + 随后的工具调用合成同一个临时轮，定稿后形状不变。
function renderLive(s, full) {
  if (!boxes.live) { renderStream(true); return; }
  const live = s.live || [];
  if (full) {
    boxes.live.innerHTML = '';
    for (const b of live) { b._node = null; b._ui = null; }
  }
  const groups = [];
  for (const b of live) {
    if (b.kind === 'msg') groups.push({ msg: b, tools: [], ui: null });
    else if (b.kind === 'tool') {
      if (!groups.length) groups.push({ msg: null, tools: [], ui: null });
      groups[groups.length - 1].tools.push(b);
    }
  }
  const showCot = !!state.settings.show_reasoning;
  let lastMsg = -1;
  groups.forEach((g, gi) => { if (g.msg) lastMsg = gi; });
  let content = false;
  let shape = false;
  groups.forEach((g, gi) => {
    const owner = g.msg || g.tools[0];
    if (!owner) return;
    if (!owner._ui) {
      owner._ui = liveTurnNode(owner);
      boxes.live.appendChild(owner._ui.node);
      shape = true;
    }
    g.ui = owner._ui;
    if (g.msg) g.msg._node = owner._ui.node;
    const r = updateLiveGroup(g, gi, s, showCot, gi === lastMsg);
    content = content || r.content;
    shape = shape || r.shape;
  });
  flushScroll(s);
  return { content: content, shape: shape };
}

/// 整帧重建前记下 #stream 的滚动位置：同会话重画（切思维链开关、重置、回档）不该把回看的人弹走。
function scanTop() {
  const box = $('#stream');
  return box && typeof box.scrollTop === 'number' ? box.scrollTop : 0;
}
function restoreTop(top) {
  const box = $('#stream');
  if (!box || typeof top !== 'number') return;
  // 先读一次 scrollHeight 逼出布局：容器刚被清空又重填，直接写 scrollTop 会被按空内容夹到 0。
  void box.scrollHeight;
  box.scrollTop = top;
}
/// 整帧重建前记下各回合内层的滚动位置（按回合 key）：同会话重画时外层与内层都要回到原处。
function scanLoopTops() {
  const tops = new Map();
  for (const lp of boxes.loops) {
    if (lp.body && typeof lp.body.scrollTop === 'number') tops.set(lp.key, lp.body.scrollTop);
  }
  return tops;
}
function restoreLoopTops(tops) {
  if (!tops) return;
  for (const lp of boxes.loops) {
    const top = scrollTopFrom(tops, lp.key);
    if (top === null || !lp.body) continue;
    // 同 restoreTop：先逼出刚重建的布局，再写 scrollTop。
    void lp.body.scrollHeight;
    lp.body.scrollTop = top;
  }
}

/// 收尾：跟随且这一帧有新内容才把外层与最新回合内层一起贴底（没有新内容不动滚动位置），
/// 不跟随就保持视口、有新内容才点亮浮标。
function settleScroll(fresh) {
  if (isFollow()) { if (fresh) scrollToBottom(); syncJump(false); }
  else syncJump(fresh);
}

/// 整帧重建：容器与全部行都重建（折叠 / <pre> 滚动由 store 恢复）。
function renderStream(force) {
  const box = $('#stream');
  const s = app.activeSession();
  if (!s) {
    boxes.done = null; boxes.live = null; boxes.typing = null; boxes.jump = null;
    boxes.owner = null; boxes.loops = [];
    boxes.follow = true;
    boxes.doneState = { owner: null, count: 0, show: null, note: '', last: null, loop: null };
    box.innerHTML = '<div class="empty">' +
      '<svg class="empty-logo" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true">' +
      '<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="1.6" fill="currentColor" stroke="none"/></svg>' +
      '<div class="tip">' + transcriptCopy.emptyTip + '</div>' +
      '<div class="hint">' + transcriptCopy.emptyHint + '</div></div>';
    const empty = box.firstChild;
    const cta = ui.btn(transcriptCopy.emptyCta, 'btn btn-primary');
    cta.onclick = () => app.openWorkspaceWizard();
    if (empty) empty.appendChild(cta);
    return;
  }
  // 切会话从最新处看起；同会话整帧重建保留回看位置（不能把正在回看的人弹走）。
  const switching = boxes.owner !== s.sid;
  const full = force === true || switching || !boxes.done || !boxes.live;
  const prevTop = scanTop();
  const prevLoopTops = switching ? null : scanLoopTops();
  const prevCount = boxes.doneState.count;
  let rebuilt = false;
  let liveFresh = false;
  if (full) {
    if (switching) setFollow(true);
    // 切会话 / 重置 / 开关变化：容器与全部行重建（折叠与 <pre> 滚动由 store 恢复）。
    boxes.done = null; boxes.live = null; boxes.typing = null; boxes.owner = null;
    box.innerHTML = '';
    buildStreamBoxes(s.sid);
    boxes.doneState.owner = null;
    renderDone(s, true);
    renderLive(s, true);
  } else {
    // 追加路径：只处理新到的定稿行；流式块只在"这一轮已经收尾"时撤下。
    // 定稿容器也可能在这一步内部整帧重建（forceFull / 计数倒退），滚动位置同样要按整帧规矩恢复。
    rebuilt = renderDone(s, false);
    if (!s.live || !s.live.length) {
      if (boxes.live) boxes.live.innerHTML = '';
      for (const b of (s.live || [])) { b._node = null; b._cot = null; b._txt = null; }
    } else {
      liveFresh = renderLive(s, false).content;
    }
  }
  const typingFresh = syncTyping(s);
  syncLoops(s);
  const frame = full || rebuilt;
  // 重建把容器清空了，滚动位置回到 0：等折叠状态与打字指示都落定后，跟随就贴底，否则写回重建前的外层与各内层位置。
  if (frame) {
    if (isFollow()) scrollToBottom();
    else { restoreTop(prevTop); restoreLoopTops(prevLoopTops); }
  }
  // 整帧重建本身不算「新消息」；只有增量真的写出了内容（定稿行、流式块、打字指示）才点亮浮标。
  settleScroll(!frame && (boxes.doneState.count !== prevCount || liveFresh || typingFresh));
  app.syncSendButton(s);
}

/* 流式增量按帧合并：一帧最多一次 DOM 写，高频分片不会把主线程塞满。 */

function scheduleLiveTick() {
  if (boxes.tickScheduled) return;
  boxes.tickScheduled = true;
  const run = () => {
    boxes.tickScheduled = false;
    renderLiveTick(app.activeSession());
  };
  if (typeof g.requestAnimationFrame === 'function') g.requestAnimationFrame(run);
  else g.setTimeout(run, 0);
}

/// 流式增量帧：只 append 新的流式节点、就地重填最后一个 Markdown 块，绝不重建已有节点；
/// 「有没有新内容」由渲染路径按数据侧判定，不读布局；折叠态只在流式容器形状变了时重算。
function renderLiveTick(s) {
  if (!s) return;
  if (!boxes.live || boxes.owner !== s.sid) { renderStream(true); return; }
  const live = renderLive(s, false);
  const typingFresh = syncTyping(s);
  if (live.shape) syncLoops(s);
  settleScroll(live.content || typingFresh);
  app.syncSendButton(s);
  app.syncStatusbar(s);
  if (s.workDirty) { s.workDirty = false; app.loadWork(s.sid, true); }
}

export { renderStream, syncTyping, scheduleLiveTick, renderLiveTick, buildStreamBoxes };

/// 挂载：装配依赖，并交出本模块的入口。
export function mount(root, deps) {
  ({ g, doc, state, ui, app } = deps);
  Object.assign(root, { renderStream, syncTyping, scheduleLiveTick, renderLiveTick, buildStreamBoxes });
}
