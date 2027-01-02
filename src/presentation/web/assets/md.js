/* Solomni 转录中心：极简 Markdown 渲染（no-build、无依赖）。
 * 安全底线：一律先转义再拼标签，链接只放行 http/https；永不把模型原文当 HTML 注入。
 * 支持：围栏代码块（含语言标注，yaml/json 等）、标题、列表、表格、引用、分隔线、
 *       行内代码、粗体、斜体、删除线、链接；段落内单换行按 <br> 保留（聊天场景更合用）。
 * 块级接口：正文按行切成互不依赖的顶层块（readBlock），markdownToHtml 与 createBlockStream 共用这一份解析；
 *       流式期间游标只重算最后一个可能未闭合的块，已闭合块的 HTML 由构造保证不再变化。 */
(function (root) {
  'use strict';

  function esc(s) {
    return String(s == null ? '' : s).replace(/[&<>"]/g, function (c) {
      return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c];
    });
  }

  // 行内：先扣下行内代码，再处理链接/粗斜体，最后把代码放回。
  function inline(s) {
    var codes = [];
    var out = esc(s).replace(/\u0060([^\u0060]+)\u0060/g, function (_, c) {
      codes.push(c);
      return '\u0000' + (codes.length - 1) + '\u0000';
    });
    out = out.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, function (_, t, u) {
      return '<a href="' + u + '" target="_blank" rel="noopener noreferrer">' + t + '</a>';
    });
    out = out.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
    out = out.replace(/__([^_]+)__/g, '<strong>$1</strong>');
    out = out.replace(/(^|[^*])\*([^*\n]+)\*/g, '$1<em>$2</em>');
    out = out.replace(/~~([^~]+)~~/g, '<del>$1</del>');
    out = out.replace(/\u0000(\d+)\u0000/g, function (_, i) {
      return '<code>' + codes[Number(i)] + '</code>';
    });
    return out;
  }

  function isBlank(l) { return /^\s*$/.test(l); }
  function isFence(l) { return /^\s*\u0060\u0060\u0060/.test(l); }
  function isHeading(l) { return /^#{1,6}\s+/.test(l); }
  function isQuote(l) { return /^\s*>\s?/.test(l); }
  function isItem(l) { return /^\s*([-*+]|\d+\.)\s+/.test(l); }

  function cells(line) {
    return line.trim().replace(/^\|/, '').replace(/\|$/, '').split('|').map(function (c) { return c.trim(); });
  }

  /* 一个顶层块的描述：标签、可选 class（代码块 / 表格）、有序列表的 start、标签内部的 HTML。
   * blockHtml 拼出的字符串必须与 markdownToHtml 的输出逐字节一致——流式按块建节点与定稿整段 innerHTML 读的是同一份数据。 */
  function blockHtml(b) {
    var open = '<' + b.tag + (b.cls ? ' class="' + b.cls + '"' : '')
      + (b.tag === 'ol' && b.start && b.start !== 1 ? ' start="' + b.start + '"' : '') + '>';
    return b.tag === 'hr' ? open : open + b.html + '</' + b.tag + '>';
  }

  /* 从第 from 行起跳过空行，按首行定块型，一直吃到这一块的终结行（或文末）。
   * 后面没有内容返回 null；否则返回 { block, line（块首行下标）, next（下一行下标） }。
   * 块与块互不依赖（没有跨块续行），所以单独渲染一块与在全文里渲染它结果相同。 */
  function readBlock(lines, from) {
    var i = from;
    while (i < lines.length && isBlank(lines[i])) i++;
    if (i >= lines.length) return null;
    var line = lines[i];
    var start = i;
    var fence = line.match(/^\s*\u0060\u0060\u0060\s*([\w+#.-]*)\s*$/);
    if (fence) {
      var lang = fence[1] || '';
      var buf = [];
      i++;
      while (i < lines.length && !/^\s*\u0060\u0060\u0060\s*$/.test(lines[i])) { buf.push(lines[i]); i++; }
      i++;
      return { line: start, next: i, block: { tag: 'pre', cls: 'md-pre', html: '<code' + (lang ? ' class="lang-' + esc(lang) + '"' : '') + '>' + esc(buf.join('\n')) + '</code>' } };
    }
    var h = line.match(/^(#{1,6})\s+(.*)$/);
    if (h) {
      var n = h[1].length;
      return { line: start, next: i + 1, block: { tag: 'h' + n, html: inline(h[2]) } };
    }
    if (/^\s*([-*_])\s*(\1\s*){2,}$/.test(line)) return { line: start, next: i + 1, block: { tag: 'hr', html: '' } };
    if (isQuote(line)) {
      var q = [];
      while (i < lines.length && isQuote(lines[i])) { q.push(lines[i].replace(/^\s*>\s?/, '')); i++; }
      return { line: start, next: i, block: { tag: 'blockquote', html: q.map(inline).join('<br>') } };
    }
    if (line.indexOf('|') >= 0 && i + 1 < lines.length && /^\s*\|?\s*:?-{2,}/.test(lines[i + 1])) {
      var head = cells(line);
      i += 2;
      var body = [];
      while (i < lines.length && lines[i].indexOf('|') >= 0) { body.push(cells(lines[i])); i++; }
      return { line: start, next: i, block: { tag: 'table', cls: 'md-table', html: '<thead><tr>' + head.map(function (c) { return '<th>' + inline(c) + '</th>'; }).join('')
        + '</tr></thead><tbody>' + body.map(function (r) {
          return '<tr>' + r.map(function (c) { return '<td>' + inline(c) + '</td>'; }).join('') + '</tr>';
        }).join('') + '</tbody>' } };
    }
    if (isItem(line)) {
      var ordered = /^\s*\d+\.\s+/.test(line);
      var begin = 1;
      if (ordered) {
        var m0 = line.match(/^\s*(\d+)\.\s+/);
        begin = m0 ? parseInt(m0[1], 10) : 1;
      }
      var items = [];
      while (i < lines.length && isItem(lines[i]) && /^\s*\d+\.\s+/.test(lines[i]) === ordered) {
        var text = lines[i].replace(/^\s*([-*+]|\d+\.)\s+/, '');
        i++;
        // 同项的续行：空行、下一个标记、标题与引用都算结束。
        while (i < lines.length && !isBlank(lines[i]) && !isItem(lines[i]) && !isFence(lines[i]) && !isHeading(lines[i]) && !isQuote(lines[i])) {
          text += '\n' + lines[i].trim();
          i++;
        }
        items.push('<li>' + inline(text).replace(/\n/g, '<br>') + '</li>');
        // 松散列表：项与项之间的空行仍属同一份列表，否则每一项都会从 1 重新编号。
        var j = i;
        while (j < lines.length && isBlank(lines[j])) j++;
        if (j > i && j < lines.length && isItem(lines[j]) && /^\s*\d+\.\s+/.test(lines[j]) === ordered) i = j;
      }
      return { line: start, next: i, block: { tag: ordered ? 'ol' : 'ul', start: ordered ? begin : 0, html: items.join('') } };
    }
    var p = [];
    while (i < lines.length && !isBlank(lines[i]) && !isFence(lines[i]) && !isHeading(lines[i]) && !isQuote(lines[i]) && !isItem(lines[i])) {
      p.push(lines[i]); i++;
    }
    return { line: start, next: i, block: { tag: 'p', html: inline(p.join('\n')).replace(/\n/g, '<br>') } };
  }

  function normalize(src) { return String(src == null ? '' : src).replace(/\r\n?/g, '\n'); }

  function markdownToHtml(src) {
    var lines = normalize(src).split('\n');
    var html = '';
    var i = 0;
    var r;
    while ((r = readBlock(lines, i))) { html += blockHtml(r.block); i = r.next; }
    return html;
  }

  /* 流式块游标：正文只会追加时，每次只重新解析最后一个可能未闭合的块，
   * 前面的块一次算定后进入 closed，不再随帧重算。
   * update(text) 返回 { blocks, tail }：blocks 是已闭合块（只读，只会增长），tail 是最后一块或 null。
   * 追加只消化新增的那一段（含 \r\n 规范化）；传入的正文不是以已消化的内容开头（整体换掉）时从头重来。 */
  function createBlockStream() {
    var rawSeen = '';
    var pendingCR = false;
    var lines = [];
    var closed = [];
    var tailFrom = 0;
    return {
      update: function (text) {
        var raw = String(text == null ? '' : text);
        var add = raw.slice(0, rawSeen.length) === rawSeen ? raw.slice(rawSeen.length) : null;
        if (add === null) {
          lines = []; closed = []; tailFrom = 0; pendingCR = false;
          add = raw;
        }
        rawSeen = raw;
        if (add) {
          var norm = add.replace(/\r\n?/g, '\n');
          if (pendingCR && norm.charAt(0) === '\n') norm = norm.slice(1);
          pendingCR = add.charAt(add.length - 1) === '\r';
          var parts = norm.split('\n');
          if (!lines.length) lines = parts;
          else {
            lines[lines.length - 1] += parts[0];
            for (var k = 1; k < parts.length; k++) lines.push(parts[k]);
          }
        }
        var tail = null;
        var i = tailFrom;
        var r;
        while ((r = readBlock(lines, i))) {
          if (tail) closed.push(tail);
          tail = r.block;
          tailFrom = r.line;
          i = r.next;
        }
        if (!tail) tailFrom = lines.length;
        return { blocks: closed, tail: tail };
      },
    };
  }

  root.markdownToHtml = markdownToHtml;
  root.createBlockStream = createBlockStream;
})(typeof globalThis !== 'undefined' ? globalThis : this);
