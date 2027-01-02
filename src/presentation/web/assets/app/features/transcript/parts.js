/* 目的：转录的行级渲染部件——Markdown 容器、折叠 store、工具卡片、长路径胶囊、单行/说明行。
 * 管：mdNode / mdBox / mdBlockNode / mdBlockFill / appendBody / fold* / flushScroll / toolDetail / toolCard /
 *   buildRootList / shortPath / reasoningBlock / lineBlock / sessionNote。
 * 不管：不决定渲染哪些行、不管整帧与增量策略（见 ./stream.js 与 ./page.js）。
 * 联动：折叠与滚动位置存在会话上（fold / scroll）；长路径根来自 state.pathRoots（由向导写入）；
 *   回执说明按码从 `../../core/i18n.js` 取文本。 */

import { notesText } from '../../core/i18n.js';

let g, doc, state, ui, app;

/// 回执轻重 → 卡片配色与图标（三档与后端的 Severity 一一对应）。
const SEVERITY = {
  info: { cls: 'ok', icon: 'check' },
  warning: { cls: 'warn', icon: 'alert' },
  error: { cls: 'bad', icon: 'close' },
};

/// 工具卡显示档位：**成败看 ok，注意事项看 severity**。
///   失败一律红叉（哪怕回执的 severity 只是 warning：非零退出算没成功）；
///   成功但带 warning（截断、围栏收窄等）仍黄叹号；成功且 info 才是绿勾。
function toolTone(t) {
  const info = t || {};
  if (info.ok === false) return SEVERITY.error;
  return SEVERITY[info.severity] || (info.ok ? SEVERITY.info : SEVERITY.error);
}

function mdNode(text) {
  const d = mdBox();
  if (typeof g.markdownToHtml === 'function') d.innerHTML = shortPath(g.markdownToHtml(text));
  else d.textContent = text;
  return d;
}

/// Markdown 容器（.md）：定稿行走 mdNode 整段 innerHTML；流式期间由 ./stream.js 按块往里落节点。
function mdBox() {
  const d = doc.createElement('div');
  d.className = 'md';
  return d;
}

/// 一个顶层块（md.js 的块描述）的节点：标签、class、start 与内部 HTML 同一块数据，
/// 所以按块拼出的容器与 mdNode 整段渲染的 HTML 同形。
function mdBlockNode(b) {
  const el = doc.createElement(b.tag);
  if (b.cls) el.className = b.cls;
  mdBlockFill(el, b);
  return el;
}

/// 就地重填一个块节点（标签不变时用）：只改这一块自己的属性与内部 HTML。
function mdBlockFill(el, b) {
  if (b.cls) el.className = b.cls;
  if (b.tag === 'ol' && b.start && b.start !== 1) el.setAttribute('start', String(b.start));
  el.innerHTML = shortPath(b.html);
}

/// 正文：**所有行同一条渲染路径**（Markdown）。
///   为什么不分两套：协作事实（计划 / 验收清单 / 交付）本身就是 Markdown，系统提示也可能是多行；
///   按种类分渲染只会让同一份事实在转录里长得不一样（用户读到的"系统行是另一种东西"）。
function appendBody(el, text) {
  // 正文必须**追加**，不能 el.innerHTML = …：那会把上面刚挂的身份标题（.who）一起抹掉，
  // 于是 agree（绿框）这类非 line 类的消息就"没了说话人"——用户不知道这句来自谁。
  el.appendChild(mdNode(text));
}

/* 折叠状态：会话级 store（key → bool）。定稿行会整帧重建，也会在回合被定点重画时换成新节点，
 * 所以折叠状态必须由「稳定键 + 会话级 store」自己保存与恢复——键取自稳定的行 id，
 * 刷新多少次都不变。CoT 与工具卡片的三处折叠共用同一个 store。 */
function foldOpen(sess, key) {
  if (!sess.fold) sess.fold = {};
  return !!sess.fold[key];
}

/// 绑定折叠：按 store 设初值，并在 toggle 时回写。
function foldBind(sess, key, d) {
  d.open = foldOpen(sess, key); // 先设初值再挂监听，避免程序化赋值触发一次回写
  d.addEventListener('toggle', () => {
    sess.fold = sess.fold || {};
    sess.fold[key] = d.open;
  });
  return d;
}

/* <pre> 的滚动位置也要自己存/恢复：定稿整帧重建时，不能把用户拖到一半的滚动条弹回去。
 * 键沿用折叠键 + ':scroll'；恢复必须在节点插入文档之后做（离屏元素的 scrollTop 在浏览器里不生效），
 * 所以这里只登记，由 flushScroll 在渲染收尾时统一写回。 */
let pendingScroll = [];

function scrollKey(key) { return key + ':scroll'; }

function flushScroll(sess) {
  for (const it of pendingScroll) {
    const v = sess.scroll && sess.scroll[scrollKey(it.key)];
    if (typeof v === 'number' && v > 0) it.pre.scrollTop = v;
  }
  pendingScroll = [];
}

/// 折叠的原始内容块：默认收起，点开才看（参数 / 结果 / 原文）。
/// literal = true 时逐字保留（「原文」是要给用户照着复制的记录，不做长路径缩写）。
function toolDetail(label, text, sess, key, literal) {
  const d = doc.createElement('details'); d.className = 'tool-raw';
  foldBind(sess, key, d);
  const s = doc.createElement('summary'); s.textContent = label;
  const pre = doc.createElement('pre'); pre.className = 'tool-pre';
  // 先转义再缩写：文字内容不变，只是把长路径显示成短式胶囊（「原文」保持逐字）。
  const shown = app.escHtml(text == null || text === '' ? '（空）' : text);
  pre.innerHTML = literal ? shown : shortPath(shown);
  const sk = scrollKey(key);
  pre.addEventListener('scroll', () => { sess.scroll = sess.scroll || {}; sess.scroll[sk] = pre.scrollTop; });
  pendingScroll.push({ pre: pre, key: key });
  d.appendChild(s); d.appendChild(pre);
  return d;
}

/// 工具调用卡片：头部只写「模块.工具名」+ 成败；参数与结果折叠在里面（折叠状态走 fold store）。
/// 流式 tool_call 与权威 transcript 的 tool 行共用这一个渲染函数，也共用同一个折叠键。
function toolCard(t, sess, key, who) {
  const info = t || {};
  const sev = toolTone(info);
  const el = doc.createElement('div');
  el.className = 'line tool-card ' + sev.cls;
  el.dataset.tip = info.speaker ? info.speaker + ' 调用工具' : '工具调用';
  // 左上角先标出**是谁**在调工具：与其它行同一条规则（每个 kind 都带身份）。
  const speaker = who || info.speaker || '';
  if (speaker) {
    const w = doc.createElement('span'); w.className = 'who'; w.textContent = speaker; el.appendChild(w);
  }
  const head = doc.createElement('div'); head.className = 'tool-head';
  const name = doc.createElement('span'); name.className = 'tool-name';
  name.textContent = (info.module ? info.module + '.' : '') + (info.name || '工具');
  const mark = doc.createElement('span'); mark.className = 'tool-mark';
  mark.appendChild(ui.icon(sev.icon));
  head.appendChild(name); head.appendChild(mark);
  el.appendChild(head);
  el.appendChild(toolDetail('参数', info.args, sess, key + ':args'));
  el.appendChild(toolDetail('结果', resultText(info), sess, key + ':output'));
  return el;
}

/// 结果正文 + 回执说明（说明按语言渲染后单独成段；两段都空时留空，由 toolDetail 显示「（空）」）。
function resultText(info) {
  const notes = notesText(info.notes);
  const out = info.output == null ? '' : String(info.output);
  if (!notes) return out;
  if (!out) return notes;
  return out.replace(/\n+$/, '') + '\n\n' + notes;
}

/* 长路径缩写：转录里是真实绝对路径（如 D:/…/session/总结/work/README.md），显示时缩成短式胶囊：
 * 落在共享区根之下 → work/相对路径；落在某 agent 沙箱根之下 → 沙箱 <agent>/相对路径；
 * 根还没拿到、或不在任何根之内 → **原样显示**（不做任何猜测性缩短）。完整路径放在 title 里。
 *
 * 安全前提（为什么可以对这个 HTML 字符串做替换）：md.js 只把 http/https 渲染成 href 且已转义，
 * 所以文件路径不可能出现在 HTML 属性里；字符类里排除 & 是为了不被 &quot; 这类实体的分号吞掉。 */

/// 从 /files 的 roots 构造匹配表；没有 roots（后端未提供 / 还没拉到）→ null = 原样显示。
function buildRootList(roots) {
  if (!roots) return null;
  const out = [];
  const add = (root, kind, name) => {
    const r = String(root == null ? '' : root).replace(/\/+$/, '');
    if (r) out.push({ root: r, kind: kind, name: name || '' });
  };
  for (const a of (roots.agents || [])) add(a && a.root, 'agent', a && a.name);
  add(roots.work, 'work');
  // 先长后短：避免父根遮住子根（agent 根先入列，同长时优先）
  out.sort((x, y) => y.root.length - x.root.length);
  return out.length ? out : null;
}

/// 匹配正则按 state.pathRoots 的引用缓存：根列表是整体替换的，换了一份才重建，缩写本身只做一次替换。
let rootMatcher = { list: null, re: null };
function rootRegex(list) {
  if (rootMatcher.list !== list) {
    const alt = list.map((it) => app.escapeRe(it.root)).join('|');
    rootMatcher = { list: list, re: new RegExp('(?:' + alt + ')/([^\\s<>\\x22\\x27&]*)', 'g') };
  }
  return rootMatcher.re;
}

/// 把正文 HTML 里的长路径替换成短式胶囊（完整路径进 title）。
function shortPath(html) {
  const src = String(html == null ? '' : html);
  const list = state.pathRoots;
  if (!list || !list.length) return src;
  const re = rootRegex(list);
  return src.replace(re, (m, rel, offset, whole) => {
    // 前面还是路径字符 → 只是一个更长路径的中间段，不动它
    const before = offset > 0 ? whole[offset - 1] : '';
    if (before && /[A-Za-z0-9_\-./\\]/.test(before)) return m;
    for (const it of list) {
      if (m.indexOf(it.root + '/') === 0) {
        const label = it.kind === 'agent' ? '沙箱 ' + it.name + '/' + rel : 'work/' + rel;
        return '<span class="ref-pill" title="' + app.escHtml(m) + '">' + app.escHtml(label) + '</span>';
      }
    }
    return m;
  });
}

/// 思维链块：永远默认折叠；展开状态记在会话的 fold store 里，流式重建也不会被收回。
function reasoningBlock(text, sess, key) {
  const d = doc.createElement('details');
  d.className = 'cot';
  foldBind(sess, key, d);
  const s = doc.createElement('summary'); s.textContent = '思维链';
  const b = doc.createElement('div'); b.className = 'cot-body'; b.textContent = text;
  b.tabIndex = 0;
  b.setAttribute('tabindex', '0');
  b.setAttribute('role', 'group');
  b.setAttribute('aria-label', '思维链内容，可滚动');
  const bodyKey = key + ':body';
  const sk = scrollKey(bodyKey);
  b.addEventListener('scroll', () => { sess.scroll = sess.scroll || {}; sess.scroll[sk] = b.scrollTop; });
  pendingScroll.push({ pre: b, key: bodyKey });
  d.appendChild(s); d.appendChild(b);
  return d;
}

/// fork 按钮：从这一行消息新建会话。
function forkButton(id, s) {
  if (!s) return null;
  const b = ui.iconButton({
    icon: 'git',
    label: '从此消息 fork',
    tip: '',
    cls: 'line-act',
    onClick: () => app.forkAt(id),
  });
  b.dataset.tip = '从这条消息 fork 一个新会话（复制消息前缀与工作状态）';
  return b;
}

/// **唯一的建块函数**：一行（渲染部件）→ 一个节点。身份在上、思维链次之、正文按 kind；工具行走卡片。
/// 定稿行与实时块都从这里出——"两处各建一次"正是身份时有时无、空块漏出来的来源。
function lineBlock(p, s, key, live) {
  if (p.tool) {
    const card = toolCard(p.tool, s, key, p.who || p.speaker);
    if (p.reasoning && state.settings.show_reasoning) card.appendChild(reasoningBlock(p.reasoning, s, key));
    return { node: card, txt: null, cot: null };
  }
  const cls = p.cls || 'line';
  const el = doc.createElement('div');
  el.className = 'line ' + cls + (live ? ' streaming' : '');
  if (p.who) {
    const w = doc.createElement('span'); w.className = 'who'; w.textContent = p.who; el.appendChild(w);
  }
  // 思维链在回答之上（先想后说）；默认折叠，展开状态由 fold store 记住（键 = 行/块的稳定键）。
  let cot = null;
  if (p.reasoning && state.settings.show_reasoning) {
    cot = reasoningBlock(p.reasoning, s, key);
    el.appendChild(cot);
  }
  let txt = null;
  if (String(p.text == null ? '' : p.text).length) {
    appendBody(el, p.text);
    txt = el.children[el.children.length - 1] || null;
  }
  // 约定文档行：摘要之下挂一个默认折叠的全文块（点开才占版面，折叠状态走同一个 store）。
  if (p.docBody) el.appendChild(toolDetail('看全文', p.docBody, s, key + ':doc', true));
  return { node: el, txt: txt, cot: cot };
}

/// 定稿行渲染到容器里（整帧重建或按回合定点重画；折叠与 <pre> 滚动状态由 store 恢复）。
/// 会话级说明（代理身份 / 已停止 / 已归档）：放转录最上方，**不冒充任何一方的发言**。
/// 它只说这条会话是什么、还该不该被驱动——正文一律来自转录本身。
function sessionNote(s) {
  if (!s) return null;
  const bits = [];
  if (s.run === 'stopped') bits.push('这条会话已停止：不会再被派发或唤醒；点「继续」解冻并接着走。');
  if (s.run === 'archived') bits.push('这条会话已归档：从会话列表收起，不再被派发或唤醒；记录都还在，可「恢复归档」。');
  if (!bits.length) return null;
  const d = doc.createElement('div');
  d.className = 'agent-note';
  d.textContent = bits.join('\n');
  return d;
}

export { mdNode, mdBox, mdBlockNode, mdBlockFill, appendBody, foldOpen, foldBind, scrollKey, flushScroll, toolDetail, toolCard, toolTone, buildRootList, shortPath, reasoningBlock, forkButton, lineBlock, sessionNote, pendingScroll };

/// 挂载：装配依赖并把本模块的入口交给组装点。
export function mount(root, deps) {
  ({ g, doc, state, ui, app } = deps);
  Object.assign(root, { mdNode, mdBox, mdBlockNode, mdBlockFill, appendBody, foldOpen, foldBind, scrollKey, flushScroll, toolDetail, toolCard, toolTone, buildRootList, shortPath, reasoningBlock, forkButton, lineBlock, sessionNote, pendingScroll });
}
