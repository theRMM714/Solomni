/* 目的：转录的纯数据映射——一行 LineView 变渲染对象，一次回复的多行合成正文 / 思维链，
 *   一次触发到收尾的多条回复合成一个「回合」。
 * 管：lineParts 的种类→样式映射，turnWorthy / turnKey / turnText / turnReasoning 四个回复级纯函数，
 *   以及 loopStarts / bodyPart / loopsOf 三个回合级纯函数。
 * 不管：不碰 DOM、不读写会话状态、不发请求；同输入必得同输出（单元测试直接 import）。
 * 联动：absorb 用它把 transcript 事件变成行；渲染层用它算一轮气泡的键与正文。 */

/* [id:tag] text → 行对象（呈现即上下文：原样收录，标签做样式） */
/// 一行 → 渲染对象：**全读结构化字段**（种类 / 说话人 / 动词 / 正文），不从正文里抠标签。
/// 服务端在落行时就把身份写进字段（见 core/events.rs 的 LineView）——
/// 这里只做"种类 → 样式"的映射：系统行、用户行、轮次分隔行、模型发言、工具卡片。
function lineParts(l) {
  const text = l.line || '';
  const speaker = l.speaker || '';
  const verb = l.verb || '';
  const kind = l.kind || '';
  const reasoning = l.reasoning || null;
  // 工具行：按调用视图渲染成卡片（说话人取自视图）。
  if (l.tool || kind === 'tool') {
    // 工具行同样要有身份（卡片左上角标出是谁在调工具）——身份是这一行的，不是正文的附属。
    return [{
      cls: 'tool',
      tool: l.tool || null,
      reasoning: reasoning,
      who: (l.tool && l.tool.speaker) || speaker,
      text: '',
      speaker: (l.tool && l.tool.speaker) || speaker,
      reply: l.reply || (l.tool && l.tool.reply) || 0,
      raw: l.raw || '',
    }];
  }
  // 压缩记录：转录里的一等行（有 id，可删除/留档/恢复）；摘要 + 从哪一行起保留原文。
  // 身份与正文分开：说话人是"压缩"，正文只讲事实（不再自带 [压缩] 前缀——那是身份该说的事）。
  if (kind === 'compacted') {
    const upTo = (l.payload && l.payload.up_to) || 0;
    return [{
      cls: 'sys compacted',
      who: speaker || '压缩',
      text: '第 ' + upTo + ' 行之前已压成摘要；此后原样保留（旧内容仍可查看）：\n' + text,
      reply: l.reply || 0,
    }];
  }
  // 内容类系统提示（含核心写下的记录行：计划 / 验收清单 / 交付）：转录里的一等行（有 id，可回档/折叠），
  // 只给人看、不进模型上下文；身份在 speaker 里，正文照常 Markdown。
  // 有说话人 = 核心署名的记录（色条用强调色），没有 = 无署名的提示（色条用警示色）。
  if (kind === 'notice') return [{ cls: 'sys notice' + (speaker ? ' record' : ''), who: speaker, text: text }];
  // 约定文档注入行：正文是给模型的上下文，给人看的是一行摘要——默认折叠，点开才看全文。
  // 身份仍是系统行（不冒充用户发言）；折叠只在呈现层，转录与发给模型的内容都不因此变短。
  // 判据取结构化字段（payload.doc），不从正文里抠标签。
  if ((kind === 'system' || l.system) && l.payload && l.payload.doc) {
    const bytes = Number(l.payload.bytes || 0);
    const note = l.payload.truncated ? '（只注入了开头）' : '';
    const nl = text.indexOf('\n');
    return [{
      cls: 'sys system doc',
      who: speaker,
      text: '约定文档 ' + l.payload.doc + ' · 全文 ' + bytes + ' 字节' + note,
      docBody: nl >= 0 ? text.slice(nl + 1) : text,
      reply: l.reply || 0,
    }];
  }
  // 系统行：系统注入的提醒/边界（没有说话人），或核心自己的行（代拟…）。
  // 派发行（核心把活派给这个 agent）同形，但带着`task` 结构化标记——它是**一次触发**：
  // 回合按它切分（见 loopStarts），不靠匹配正文里的"派活"字样。
  if (kind === 'system' || l.system) {
    return [{ cls: 'sys system', who: speaker, text: text, task: l.task === true }];
  }
  // 讨论的轮次分隔行：身份是"轮次"，正文是号（结构化字段，不从文本里拆括号）。
  if (kind === 'round') return [{ cls: 'sys round', who: '', text: speaker + ' ' + text }];
  // 用户说的行：标签在字段里（需求/开始/撤回/名单…），界面上就是"用户 + 那句话"。
  if (kind === 'user') return [{ cls: 'user', who: '用户', text: text }];
  // 模型发言：动词决定样式；"降级"是结构化信号（不在正文里找说明文案）。
  const cls = verb === 'agree' ? 'ok' : verb === 'leave' ? 'sys' : verb === 'ask' ? 'plan' : 'line';
  const deg = l.degraded === true;
  return [{
    cls: deg ? 'sys' : cls,
    who: speaker + (verb ? ' · ' + verb : '') + (deg ? ' · 信封缺失' : ''),
    text: text,
    speaker: speaker,
    verb: verb,
    degraded: deg,
    reply: l.reply || 0,
    raw: l.raw || '',
  }];
}

function turnWorthy(p) {
  return (p.cls === 'line' || p.cls === 'ok' || p.cls === 'tool') && typeof p.id === 'number';
}

function turnKey(group) {
  return group.reply ? 'R' + group.reply : 'K' + group.id;
}

function turnText(parts) {
  return parts
    .filter((p) => p.cls !== 'tool')
    .map((p) => String(p.text == null ? '' : p.text))
    .filter((t) => t.trim())
    .join('\n\n');
}

function turnReasoning(parts) {
  // reasoning 可能挂在第一条 tool 行上（模型只发工具调用、没有正文）；不能按 cls 过滤掉。
  const seen = new Set();
  const out = [];
  for (const p of parts) {
    const r = p.reasoning;
    if (!r || seen.has(r)) continue;
    seen.add(r);
    out.push(r);
  }
  return out.join('\n\n');
}

/* ---------- 回合：一次触发到收尾 ---------- */

/// 回合的起行：用户说的、讨论的轮次分隔行、核心派发的任务行。
/// 为什么是这三行：它们各自开启一段"等模型回答"的工作；而「继续」不落行——
/// 它并进当前回合，这正是用户说的"从开始回复到收尾算一轮"。
function loopStarts(p) {
  if (!p) return false;
  if (p.cls === 'user' || p.cls === 'sys round') return true;
  return p.task === true;
}

/// 助手正文：折叠一个回合时，只有"该回合末条是助手正文"才留在折叠外面。
/// 工具卡、思维链、系统行都不算——它们是那一轮的中间产物。
function bodyPart(p) {
  if (!p) return false;
  if (p.cls !== 'line' && p.cls !== 'ok' && p.cls !== 'plan') return false;
  return String(p.text == null ? '' : p.text).trim() !== '';
}

/** @typedef {{ key: string, who: any, parts: any[], tail: any }} LoopGroup */
/// 行序列 → 回合列表：一次触发开启一个回合；触发之前的行（会话说明、开场记录）自成一回合。
/// 返回 [{ key, who, parts, tail }]：key 取起行的 id（会话内稳定，折叠状态按它存），
/// tail 只在**末行是助手正文**时有值——那是折叠后仍要留在外面的一条。
function loopsOf(parts) {
  /** @type {LoopGroup[]} */
  const list = [];
  /** @type {LoopGroup|null} */
  let cur = null;
  for (const p of parts || []) {
    if (!cur || loopStarts(p)) {
      cur = {
        key: 'L' + (typeof p.id === 'number' ? p.id : 'P' + list.length),
        who: p.who || p.speaker || '',
        parts: [],
        tail: null,
      };
      list.push(cur);
    }
    cur.parts.push(p);
  }
  for (const lp of list) lp.tail = bodyPart(lp.parts[lp.parts.length - 1]) ? lp.parts[lp.parts.length - 1] : null;
  return list;
}

export { lineParts, turnWorthy, turnKey, turnText, turnReasoning, loopStarts, bodyPart, loopsOf };
