/* 目的：提交历史的查看：先选择当前会话树的工作树（主线或某个 agent work），再分页看该 work 的提交、详情与文件预览。
 * 管：`openWorkHistory` 的工作树选择、该 work 的分页弹层、`previewCommitFile`。
 * 不管：工作卡本身与上下文/工具浮层（见 work.js）；取数与状态落库由 work.js 的 `loadWork` 负责。
 * 联动：由 app/main.js 装配；`work.js` 经 app.openWorkHistory 晚绑定打开，弹层与提示走 ui/ 与 dialog。 */

import { workCopy } from './copy.js';

let doc, api, ui, app;
let btn;
const commandUrl = (...a) => app.commandUrl(...a);
const loadWork = (...a) => app.loadWork(...a);
const popoverNote = (...a) => app.popoverNote(...a);
const popoverRow = (...a) => app.popoverRow(...a);

function openWorkHistory(s, selected) {
  loadWork(s.sid, true);
  ui.openModal('提交历史 · ' + s.sid, (c) => {
    const wrap = doc.createElement('div');
    wrap.className = 'work-history';
    const side = doc.createElement('div');
    side.className = 'work-history-side';
    const chooser = doc.createElement('div');
    chooser.className = 'work-history-chooser';
    const chooserTitle = doc.createElement('div');
    chooserTitle.className = 'work-target-title';
    chooserTitle.textContent = '选择工作树';
    const chooserHint = doc.createElement('div');
    chooserHint.className = 'work-meta';
    chooserHint.textContent = '选择主线或这个会话下的某个 agent work，再查看它的提交历史。';
    const targetList = doc.createElement('div');
    targetList.className = 'work-history-list work-target-list';
    chooser.appendChild(chooserTitle); chooser.appendChild(chooserHint); chooser.appendChild(targetList);
    const pane = doc.createElement('div');
    pane.className = 'work-history-pane'; pane.hidden = true;
    const branch = doc.createElement('div');
    branch.className = 'work-history-branch';
    const branchName = doc.createElement('span');
    branchName.className = 'work-history-branch-name';
    const branchBadge = doc.createElement('span');
    branchBadge.className = 'badge-soft';
    const switchBtn = btn('← 切换工作树', 'btn btn-ghost work-history-switch');
    branch.appendChild(branchName); branch.appendChild(branchBadge); branch.appendChild(switchBtn);
    const list = doc.createElement('div');
    list.className = 'work-history-list';
    const pager = doc.createElement('div');
    pager.className = 'work-pager';
    pane.appendChild(branch); pane.appendChild(list); pane.appendChild(pager);
    const detail = doc.createElement('div');
    detail.className = 'work-detail'; detail.hidden = true;
    side.appendChild(chooser); side.appendChild(pane);
    wrap.className = 'work-history choosing';
    wrap.appendChild(side); wrap.appendChild(detail);
    c.body.appendChild(wrap);
    c.setMsg(workCopy.historyNote);
    let target = null;
    let page = null;
    let view = null;
    let current = 1;
    let pageSize = 20;
    let totalPages = 0;
    let totalItems = 0;
    let selectedId = null;
    let pendingSelected = selected || null;
    let loading = false;
    let seq = 0;
    let targetSeq = 0;
    const headId = () => page && page.head ? page.head.id : null;

    const paintTargets = (targets) => {
      targetList.innerHTML = '';
      if (!targets.length) {
        const none = doc.createElement('div');
        none.className = 'work-empty';
        none.textContent = '没有可查看的工作树。';
        targetList.appendChild(none);
        return;
      }
      for (const t of targets) {
        const row = doc.createElement('button');
        row.type = 'button';
        row.className = 'work-target-row';
        row.dataset.worktree = t.id;
        const head = doc.createElement('div');
        head.className = 'work-target-row-head';
        const name = doc.createElement('span');
        name.className = 'work-target-name';
        name.textContent = t.label;
        const badge = doc.createElement('span');
        badge.className = 'badge-soft' + (t.is_main ? ' ok' : '');
        badge.textContent = t.is_main ? '主线 · 共享区' : '会话 work';
        head.appendChild(name); head.appendChild(badge);
        const meta = doc.createElement('div');
        meta.className = 'work-meta';
        meta.textContent = t.head
          ? '当前 head #' + t.head.id + ' · ' + t.head.author + ' · ' + app.timeAgo(t.head.time)
          : '还没有提交';
        row.appendChild(head); row.appendChild(meta);
        if (t.head) {
          const msg = doc.createElement('div');
          msg.className = 'work-msg';
          msg.textContent = t.head.message;
          row.appendChild(msg);
        }
        row.onclick = () => chooseTarget(t);
        targetList.appendChild(row);
      }
    };

    const loadTargets = async () => {
      const mine = ++targetSeq;
      targetList.innerHTML = '';
      const loadingNote = doc.createElement('div');
      loadingNote.className = 'work-empty';
      loadingNote.textContent = '正在读取工作树…';
      targetList.appendChild(loadingNote);
      c.setMsg(workCopy.historyNote);
      try {
        const r = await api('POST', commandUrl('work_history_targets'), { session_id: s.sid });
        if (mine !== targetSeq) return;
        const targets = r.targets || [];
        paintTargets(targets);
        if (pendingSelected) {
          const main = targets.find((t) => t.is_main);
          if (main) chooseTarget(main, pendingSelected);
        }
      } catch (e) {
        if (mine !== targetSeq) return;
        targetList.innerHTML = '';
        const err = doc.createElement('div');
        err.className = 'work-empty';
        err.textContent = '读取工作树失败：' + e.message;
        targetList.appendChild(err);
        c.setMsg('读取工作树失败：' + e.message, true);
      }
    };

    const chooseTarget = (t, preselected) => {
      if (loading) return;
      target = t;
      pendingSelected = preselected || null;
      page = null; view = null; current = 1; totalPages = 0; totalItems = 0; selectedId = null;
      chooser.hidden = true; pane.hidden = false; detail.hidden = false;
      wrap.className = 'work-history';
      branchName.textContent = t.label;
      branchBadge.textContent = t.is_main ? '主线 · 共享区' : '会话 work';
      branchBadge.className = 'badge-soft' + (t.is_main ? ' ok' : '');
      list.innerHTML = ''; pager.innerHTML = '';
      detail.innerHTML = '<div class="work-empty">读取中…</div>';
      loadPage(1, true);
    };

    const showTargets = () => {
      if (loading) return;
      target = null; page = null; view = null; current = 1; totalPages = 0; totalItems = 0;
      selectedId = null; pendingSelected = null;
      chooser.hidden = false; pane.hidden = true; detail.hidden = true;
      wrap.className = 'work-history choosing';
      detail.innerHTML = ''; list.innerHTML = ''; pager.innerHTML = '';
      loadTargets();
    };
    switchBtn.onclick = showTargets;

    const paintDetail = async (id) => {
      if (!id) {
        detail.innerHTML = '<div class="work-empty">选一条提交看详情。</div>';
        return;
      }
      detail.innerHTML = '<div class="work-empty">读取中…</div>';
      let d;
      try {
        d = (await api('POST', commandUrl('work_show'), { session_id: s.sid, commit: id })).commit;
      } catch (e) {
        detail.innerHTML = '';
        detail.appendChild(popoverNote('读取失败：' + e.message, 'err'));
        return;
      }
      detail.innerHTML = '';
      const head = doc.createElement('div');
      head.className = 'work-detail-head';
      const title = doc.createElement('div');
      title.className = 'work-detail-title';
      title.textContent = '#' + d.id + (d.parent ? ' ← #' + d.parent : '');
      const badge = doc.createElement('span');
      badge.className = 'badge-soft' + (String(headId()) === String(d.id) ? ' ok' : '');
      badge.textContent = String(headId()) === String(d.id) ? '当前 head' : '历史提交';
      head.appendChild(title); head.appendChild(badge);
      detail.appendChild(head);
      detail.appendChild(popoverRow('作者 / 时间', d.author + ' · ' + app.fmtDateTime(d.time)));
      const msg = doc.createElement('div');
      msg.className = 'commit-msg';
      msg.textContent = d.message;
      detail.appendChild(msg);
      const chHead = doc.createElement('div');
      chHead.className = 'work-meta';
      chHead.textContent = '改动 ' + d.changes.length + ' 处' + (d.changes_truncated ? '（已截断）' : '');
      detail.appendChild(chHead);
      const changes = doc.createElement('div');
      changes.className = 'change-list';
      for (const ch of d.changes) {
        const row = doc.createElement('button');
        row.type = 'button';
        row.className = 'change-row';
        const kind = doc.createElement('span');
        kind.className = 'change-kind ' + ch.kind;
        kind.textContent = ch.kind === 'add' ? '新增' : ch.kind === 'modify' ? '修改' : '删除';
        const path = doc.createElement('span');
        path.className = 'change-path';
        path.textContent = ch.path;
        const size = doc.createElement('span');
        size.className = 'change-size';
        size.textContent = ch.size + ' B';
        row.appendChild(kind); row.appendChild(path); row.appendChild(size);
        if (ch.kind !== 'delete') {
          row.dataset.tip = '预览该提交里的这个文件';
          row.onclick = () => previewCommitFile(detail, s, d.id, ch.path);
        } else {
          row.disabled = true;
          row.title = '该提交删除了这个文件';
        }
        changes.appendChild(row);
      }
      detail.appendChild(changes);
    };

    const paintList = () => {
      list.innerHTML = '';
      if (!page) return;
      for (const cm of page.commits) {
        const row = doc.createElement('button');
        row.type = 'button';
        row.dataset.commit = String(cm.id);
        row.className = 'work-row' + (cm.on_head ? ' current' : '');
        const rh = doc.createElement('div'); rh.className = 'work-row-head';
        const id = doc.createElement('span'); id.className = 'work-id'; id.textContent = '#' + cm.id;
        const meta = doc.createElement('span'); meta.className = 'work-meta';
        meta.textContent = (cm.on_head ? '当前线 · ' : '已离开 · ') + cm.author + ' · ' + app.timeAgo(cm.time) + ' · ' + cm.changes + ' 处';
        rh.appendChild(id); rh.appendChild(meta);
        const m = doc.createElement('div'); m.className = 'work-msg'; m.textContent = cm.message;
        row.appendChild(rh); row.appendChild(m);
        row.onclick = () => { selectedId = cm.id; paintDetail(cm.id); };
        list.appendChild(row);
      }
      if (!page.commits.length) {
        const empty = doc.createElement('div');
        empty.className = 'work-empty';
        empty.textContent = '还没有提交。';
        list.appendChild(empty);
      }
    };

    const loadPage = async (nextPage, fresh) => {
      if (loading) return;
      loading = true;
      switchBtn.disabled = true;
      paintPager();
      const mine = ++seq;
      try {
        const body = { session_id: s.sid, worktree: target.id, page: nextPage, page_size: pageSize };
        if (!fresh && view) body.view = view;
        const r = (await api('POST', commandUrl('work_history_page'), body)).history;
        if (mine !== seq) return;
        page = r;
        view = r.view;
        current = r.page;
        totalPages = r.total_pages;
        totalItems = r.total_items;
        if (fresh) { selectedId = pendingSelected; pendingSelected = null; }
        paintList();
        if (!selectedId) selectedId = r.head ? r.head.id : (r.commits[0] && r.commits[0].id);
        paintDetail(selectedId);
        c.setMsg(workCopy.historyNote);
      } catch (e) {
        if (mine !== seq) return;
        c.setMsg('读取提交历史失败：' + e.message, true);
      } finally {
        if (mine === seq) { loading = false; switchBtn.disabled = false; paintPager(); }
      }
    };

    const jumpTo = (n) => {
      if (loading) return;
      if (!Number.isInteger(n) || n < 1 || n > totalPages) {
        c.setMsg('请输入 1 到 ' + Math.max(1, totalPages) + ' 的页码', true);
        return;
      }
      loadPage(n, false);
    };

    const paintPager = () => {
      pager.innerHTML = '';
      if (!page || totalPages === 0) return;
      const meta = doc.createElement('div');
      meta.className = 'work-pager-meta';
      meta.textContent = '第 ' + current + ' / ' + totalPages + ' 页 · 共 ' + totalItems + ' 条';
      pager.appendChild(meta);
      const nav = doc.createElement('div');
      nav.className = 'work-pager-nav';
      const prev = btn('上一页', 'btn btn-ghost');
      prev.disabled = loading || current <= 1;
      prev.onclick = () => jumpTo(current - 1);
      nav.appendChild(prev);
      const nums = new Set([1, totalPages, current]);
      for (let i = Math.max(1, current - 2); i <= Math.min(totalPages, current + 2); i++) nums.add(i);
      if (current <= 3) for (let i = 2; i <= Math.min(4, totalPages); i++) nums.add(i);
      if (current >= totalPages - 2) for (let i = Math.max(1, totalPages - 3); i < totalPages; i++) nums.add(i);
      const ordered = Array.from(nums).sort((x, y) => x - y);
      let last = 0;
      for (const n of ordered) {
        if (n - last > 1) {
          const gap = doc.createElement('span');
          gap.className = 'work-pager-gap';
          gap.textContent = '…';
          nav.appendChild(gap);
        }
        const b = btn(String(n), 'btn btn-ghost work-page-num' + (n === current ? ' current' : ''));
        b.disabled = loading;
        if (n === current) b.setAttribute('aria-current', 'page');
        b.onclick = () => jumpTo(n);
        nav.appendChild(b);
        last = n;
      }
      const next = btn('下一页', 'btn btn-ghost');
      next.disabled = loading || current >= totalPages;
      next.onclick = () => jumpTo(current + 1);
      nav.appendChild(next);
      pager.appendChild(nav);

      const tools = doc.createElement('div');
      tools.className = 'work-pager-tools';
      const jump = doc.createElement('span');
      jump.className = 'work-jump';
      const input = doc.createElement('input');
      input.type = 'number'; input.min = '1'; input.max = String(totalPages);
      input.className = 'work-jump-input'; input.placeholder = '页码';
      input.setAttribute('aria-label', '跳转页码');
      const go = btn('跳转', 'btn btn-ghost');
      go.disabled = loading;
      const doJump = () => jumpTo(Number(input.value));
      go.onclick = doJump;
      input.onkeydown = (e) => { if (e.key === 'Enter') { e.preventDefault(); doJump(); } };
      jump.appendChild(input); jump.appendChild(go);
      tools.appendChild(jump);
      const size = doc.createElement('select');
      size.className = 'work-page-size'; size.setAttribute('aria-label', '每页条数');
      for (const n of [20, 50, 100]) {
        const opt = doc.createElement('option');
        opt.value = String(n); opt.textContent = '每页 ' + n + ' 条';
        if (n === pageSize) opt.selected = true;
        size.appendChild(opt);
      }
      size.disabled = loading;
      size.onchange = () => { pageSize = Number(size.value); loadPage(1, true); };
      tools.appendChild(size);
      const refresh = btn('刷新', 'btn btn-ghost');
      refresh.disabled = loading;
      refresh.onclick = () => loadPage(1, true);
      tools.appendChild(refresh);
      pager.appendChild(tools);
    };

    loadTargets();
  }, true);
}

async function previewCommitFile(holder, s, commit, path) {
  const old = holder.querySelector('.file-preview');
  if (old) old.remove();
  const box = doc.createElement('div');
  box.className = 'file-preview';
  box.appendChild(popoverNote('读取 ' + path + ' …'));
  holder.appendChild(box);
  try {
    const r = (await api('POST', commandUrl('work_show'), { session_id: s.sid, commit, path })).file;
    box.innerHTML = '';
    box.appendChild(popoverRow('文件', r.path));
    box.appendChild(popoverRow('大小 / 类型', r.size + ' B · ' + (r.media_type || '未知')));
    if (r.too_large) box.appendChild(popoverNote('超过共享区单文件上限：只给元信息，不预览。'));
    else if (r.text == null) box.appendChild(popoverNote('二进制 / 非 UTF-8：只给元信息。'));
    else {
      const pre = doc.createElement('pre');
      pre.textContent = r.text + (r.truncated ? '\n…（预览已截断，共 ' + r.size + ' B）' : '');
      box.appendChild(pre);
    }
  } catch (e) {
    box.innerHTML = '';
    box.appendChild(popoverNote('读取失败：' + e.message, 'err'));
  }
}

export function mount(root, deps) {
  ({ doc, api, ui, app } = deps);
  btn = ui.btn;
  Object.assign(root, { openWorkHistory, previewCommitFile });
}
