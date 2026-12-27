/* 目的：设置中心「运行包」页：已装版本、占用/定版、安装计划与卸载确认。
 * 管：列表渲染、安装弹层（先检查后确认）、卸载弹层（被占用时只展示占用者）。
 * 不管：清单校验与占用判定（后端 runtime 用例）、通用弹层框架（ui/modal.js）。
 * 联动：hub.js 经 app.buildRuntimesPage 调用；接口 GET /api/runtimes、POST /api/runtimes/install|remove。 */

let doc, api, ui, app;

/** 挂载：把本功能的入口登记到 app；跨功能调用一律经 app 晚绑定。 */
export function mount(root, deps) {
  ({ doc, api, ui, app } = deps);
  Object.assign(root, { buildRuntimesPage, openRuntimeInstall, openRuntimeRemove });
}

function el(tag, cls, text) {
  const n = doc.createElement(tag);
  if (cls) n.className = cls;
  if (text !== undefined) n.textContent = text;
  return n;
}

function sortedUnique(list) {
  return Array.from(new Set(list || [])).sort();
}

/// 设置中心第 N 页：运行包。
function buildRuntimesPage(c) {
  c.body.innerHTML = '';
  c.body.appendChild(ui.detail('模块的 runtimes: 声明靠运行包满足；版本由每个会话的定版决定，不替它选。'));
  const bar = el('div', 'wf-inline');
  const dirLine = el('div', 'cfg-dir', '读取中…');
  bar.appendChild(dirLine);
  const rescan = ui.btn('重新扫描', 'btn');
  const install = ui.btn('安装运行包…', 'btn btn-primary');
  bar.appendChild(rescan);
  bar.appendChild(install);
  c.body.appendChild(bar);
  const list = el('div', 'storage-report');
  list.textContent = '读取中…';
  c.body.appendChild(list);
  const reload = async () => {
    try {
      const r = await api('GET', '/api/runtimes');
      dirLine.textContent = '依赖文件夹　' + (r.dir || '');
      renderRuntimes(c, list, r, reload);
    } catch (e) {
      list.textContent = '读不到：' + e.message;
    }
  };
  rescan.onclick = reload;
  install.onclick = () => openRuntimeInstall(reload);
  reload();
}

function renderRuntimes(c, box, data, reload) {
  box.innerHTML = '';
  const packages = data.packages || [];
  if (!packages.length) {
    box.appendChild(ui.emptyHint('（还没有安装任何运行包）'));
  }
  const groups = new Map();
  for (const p of packages) {
    if (!groups.has(p.id)) groups.set(p.id, []);
    groups.get(p.id).push(p);
  }
  for (const id of Array.from(groups.keys()).sort()) {
    const versions = groups.get(id);
    const cap = el('div', 'storage-cat');
    const head = el('div', 'storage-cat-head');
    const title = el('span', 'storage-cat-title', id);
    head.appendChild(title);
    const declarers = sortedUnique(versions.flatMap((p) => p.declarers || []));
    const usedBy = sortedUnique(versions.flatMap((p) => p.usedBy || []));
    head.appendChild(el('span', 'storage-cat-note',
      declarers.length ? '被模块声明：' + declarers.join('、') : '没有模块声明这个能力'));
    cap.appendChild(head);
    if (usedBy.length) {
      cap.appendChild(ui.callout({ tone: 'warn', title: '卸载前需要先停止', text: '正在使用：' + usedBy.join('、') + '。先停掉这些会话或常驻服务，才能卸载这个能力的版本。' }));
    }
    for (const p of versions.slice().sort((a, b) => a.version.localeCompare(b.version))) {
      const row = el('div', 'storage-item');
      const main = el('div', 'storage-item-main');
      const line = el('div', 'cfg-line');
      const bytes = (typeof app.fmtBytes === 'function') ? app.fmtBytes(p.bytes || 0) : (p.bytes || 0) + ' B';
      line.textContent = p.version + '　·　' + bytes + '　·　' + (p.files || 0) + ' 个文件' +
        (p.manual ? '　·　手工投放（无安装记录）' : '');
      main.appendChild(line);
      if (p.source) main.appendChild(ui.detail('来源：' + p.source));
      if ((p.pinnedBy || []).length) {
        main.appendChild(el('div', 'cfg-line', '定版会话：' + p.pinnedBy.join('、')));
      }
      row.appendChild(main);
      const acts = el('div', 'storage-item-actions');
      const rm = ui.btn('卸载…', 'btn');
      rm.onclick = () => openRuntimeRemove(p, reload);
      acts.appendChild(rm);
      row.appendChild(acts);
      cap.appendChild(row);
    }
    box.appendChild(cap);
  }
  const rejected = data.rejected || [];
  if (rejected.length) {
    box.appendChild(ui.sectionTitle('拒收的运行包目录（原因原文）'));
    for (const r of rejected) box.appendChild(el('div', 'cfg-line cfg-bad', '· ' + r));
  }
}

/// 安装弹层：先检查（yes=false 只读预览）→ 没阻塞且非幂等才给「确认安装」。
function openRuntimeInstall(reload) {
  ui.openModal('安装运行包', (c) => {
    const src = el('input');
    src.type = 'text';
    src.placeholder = '本地目录 / 本地归档路径，或 https 归档 URL';
    c.body.appendChild(ui.field('来源', src));
    const sha = el('input');
    sha.type = 'text';
    sha.placeholder = '可选：归档文件的 sha256（目录来源不能填）';
    c.body.appendChild(ui.field('校验 sha256', sha));
    c.body.appendChild(ui.detail('支持本地目录、本地归档（tar / tar.gz / tar.zst / tar.xz / zip）与 https 归档 URL。安装后新会话立即能定版；已装配的会话重新启用后生效。'));
    const out = el('div', 'cfg-log');
    c.body.appendChild(out);
    const actions = el('div', 'wf-inline');
    const check = ui.btn('检查', 'btn btn-primary');
    const cancel = ui.btn('取消', 'btn btn-ghost');
    cancel.onclick = c.close;
    actions.appendChild(check);
    actions.appendChild(cancel);
    c.body.appendChild(actions);
    const invalidate = () => { out.innerHTML = ''; };
    src.addEventListener('input', invalidate);
    sha.addEventListener('input', invalidate);
    check.onclick = async () => {
      const source = src.value.trim();
      if (!source) { c.setMsg('给一个来源（本地路径或 https URL）', true); return; }
      c.setMsg('正在检查…');
      out.innerHTML = '';
      try {
        const r = await api('POST', '/api/runtimes/install', {
          source, sha256: sha.value.trim() || undefined, yes: false,
        });
        renderInstallPlan(c, out, r, reload, () => src.value.trim(), () => sha.value.trim());
        c.setMsg('');
      } catch (e) {
        c.setMsg(e.message, true);
      }
    };
  }, true);
}

function renderInstallPlan(c, out, r, reload, sourceOf, shaOf) {
  out.innerHTML = '';
  out.appendChild(el('div', 'cfg-line', '安装计划：' + r.id + ' ' + r.version + '（' + r.kind + '）'));
  out.appendChild(el('div', 'cfg-line', (r.bytes || 0) + ' 字节 · ' + (r.files || 0) + ' 个文件 · sha256 ' + (r.sha256 || '') ));
  if ((r.warnings || []).length) out.appendChild(ui.callout({ tone: 'warn', title: '安装前注意', items: r.warnings }));
  if ((r.problems || []).length) out.appendChild(ui.callout({ tone: 'error', title: '不能安装', items: (r.problems || []).map((p) => '阻止：' + p) }));
  if (r.alreadyInstalled) {
    out.appendChild(ui.callout({ tone: 'ok', title: '已是最新', text: '已安装且内容一致：重装幂等，没有改动。' }));
    return;
  }
  if ((r.problems || []).length) return;
  const ok = ui.btn('确认安装', 'btn btn-primary');
  ok.onclick = async () => {
    ok.disabled = true;
    c.setMsg('正在安装…');
    try {
      const done = await api('POST', '/api/runtimes/install', {
        source: sourceOf(), sha256: shaOf() || undefined, yes: true,
      });
      ui.toast('ok', '已安装 ' + done.id + ' ' + done.version);
      c.close();
      await reload();
    } catch (e) {
      ok.disabled = false;
      c.setMsg(e.message, true);
    }
  };
  out.appendChild(ok);
}

/// 卸载弹层：先问预览（占用者原样点名）；只有 removable 才出现「确认卸载」。
function openRuntimeRemove(p, reload) {
  ui.openModalLayer('卸载 ' + p.id + ' ' + p.version, (c) => {
    const out = el('div', 'cfg-log', '读取中…');
    c.body.appendChild(out);
    const cancel = ui.btn('取消', 'btn btn-ghost');
    cancel.onclick = c.close;
    c.body.appendChild(cancel);
    (async () => {
      try {
        const r = await api('POST', '/api/runtimes/remove', { id: p.id, version: p.version, yes: false });
        out.textContent = '';
        out.appendChild(el('div', 'cfg-line', '将删除 ' + r.id + ' ' + r.version + '（' + (r.bytes || 0) + ' 字节 · ' + (r.files || 0) + ' 个文件）'));
        if ((r.warnings || []).length) out.appendChild(ui.callout({ tone: 'warn', title: '卸载前注意', items: r.warnings }));
        if (!r.removable) {
          out.appendChild(ui.callout({ tone: 'error', title: '现在不能卸载', text: '这个能力正在使用。', items: r.blockers || [] }));
          return;
        }
        const ok = ui.btn('确认卸载', 'btn btn-primary');
        ok.onclick = async () => {
          ok.disabled = true;
          c.setMsg('正在卸载…');
          try {
            const done = await api('POST', '/api/runtimes/remove', { id: p.id, version: p.version, yes: true });
            ui.toast('ok', '已卸载 ' + done.id + ' ' + done.version);
            c.close();
            await reload();
          } catch (e) {
            ok.disabled = false;
            c.setMsg(e.message, true);
          }
        };
        out.appendChild(ok);
      } catch (e) {
        out.textContent = '读不到卸载预览：' + e.message;
      }
    })();
  }, true);
}
