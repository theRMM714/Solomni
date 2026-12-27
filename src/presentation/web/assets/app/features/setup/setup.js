/* 目的：依赖补齐：一键执行 setup 动作，并把命令输出与诊断翻译成人话。
 * 管：补齐弹层的进度展示与轮询。
 * 不管：动作清单与执行（后端 /api/commands）、弹层栈（ui/modal.js）。
 * 联动：shell 的横幅与向导调用 openSetupModal / setupAction。
 */
import { setupCopy } from './copy.js';

let doc, api, ui, app;
let btn;
/** 挂载：把本功能的入口登记到 app；跨功能调用一律经 app 晚绑定。 */
export function mount(root, deps) {
  ({ doc, api, ui, app } = deps);
  ({ btn } = ui);
  Object.assign(root, { setupAction, openSetupModal, diagnosisText });
}
/* ---------- 依赖补齐：把"缺什么"变成"点一下装上" ----------
 * 判据全在后端：`/api/setup/plan?policy=` 由那个策略自己登记的补齐器列清单（界面不自己挑条目——挑错了会把已装的重下一遍）。
 * 这里只做两步确认（先看清单、再下载）与进度；装完即生效，不需要重启。
 * 进度必须**看得见**：作业一起就进进度视图（当前步骤 + 滚动日志 + 取消）；关掉窗再打开也接着显示正在跑的那一次。 */
function setupAction(before, target, onDone) {
  const name = (target && target.name) || '';
  const b = btn('补齐依赖…' + (name ? '（' + name + '）' : ''), 'btn btn-block');
  b.onclick = () => {
    try {
      if (before) before();
      openSetupModal(target || {}, onDone);
    } catch (e) { ui.notice('打开补齐弹层失败', e.message, 'err'); }
  };
  return b;
}

function openSetupModal(target, onDone) {
  const policy = (target && target.policy) || '';
  const name = (target && target.name) || policy;
  ui.openModal('补齐依赖' + (name ? '（' + name + '）' : ''), (c) => {
    const box = doc.createElement('div'); box.className = 'cfg';
    c.body.appendChild(box);
    const log = doc.createElement('div'); log.className = 'cfg-log';
    c.body.appendChild(log);
    const finish = () => { c.close(); if (onDone) onDone(); };

    // 缺什么由策略说（plan），作业进度由引擎说（status）：两步各读各的，界面不自己推。
    async function load() {
      box.innerHTML = '';
      log.textContent = '';
      box.appendChild(ui.hint('正在读这个执行环境缺什么…'));
      let plan = null;
      let st = null;
      try {
        plan = await api('GET', '/api/setup/plan?policy=' + encodeURIComponent(policy));
        st = await api('GET', '/api/setup/status');
      } catch (e) {
        box.innerHTML = '';
        box.appendChild(ui.callout({ tone: 'error', title: '读不到依赖状态', text: e.message }));
        return;
      }
      box.innerHTML = '';
      const job = (st && st.job) || {};
      // 关掉窗又打开：这一次还在跑就接着显示它，而不是再起一个（后端会拒绝第二个作业）。
      if (job.running) { watch(st); return; }
      const steps = (plan && plan.steps) || [];
      if (!steps.length) {
        box.appendChild(ui.callout({ tone: 'ok', title: '依赖已齐', text: '这个执行环境不需要补齐。' }));
        const close = btn('关闭', 'btn btn-block'); close.onclick = finish;
        box.appendChild(close);
        return;
      }
      box.appendChild(ui.div('cfg-sec-title', '要装 ' + steps.length + ' 条（只写项目内，不动系统）'));
      let total = 0;
      for (const d of steps) {
        total += d.size_mb || 0;
        const line = doc.createElement('div');
        line.className = 'cfg-line';
        line.textContent = '· ' + (d.label || d.id) + (d.size_mb ? '（约 ' + d.size_mb + ' MB）' : '') + (d.note ? '：' + d.note : '');
        box.appendChild(line);
        if (d.url) { const u = doc.createElement('div'); u.className = 'cfg-dir'; u.textContent = d.url; box.appendChild(u); }
      }
      box.appendChild(ui.hint('合计约 ' + total + ' MB：从网络下载后解包进项目内的 .vm/。'));
      const go = btn('开始下载安装', 'btn btn-primary btn-block');
      go.onclick = () => start(steps.map((s) => s.id), go);
      box.appendChild(go);
      const later = btn('取消', 'btn btn-block'); later.onclick = c.close;
      box.appendChild(later);
    }

    async function start(ids, go) {
      go.disabled = true;
      c.setMsg('正在起补齐作业…');
      try { await api('POST', '/api/setup/ensure', { policy, deps: ids, confirm: true }); }
      catch (e) { go.disabled = false; c.setMsg('起作业失败：' + e.message, true); return; }
      c.setMsg('作业已开始：正在下载并解包（进度见下面）');
      watch({ job: { seq: 0, running: true } });
    }

    // 进度视图：当前步骤 + 滚动日志 + 取消。轮询是长连接（服务端挂到有新行或 20s 到点）。
    function watch(st) {
      box.innerHTML = '';
      log.textContent = '';
      box.appendChild(ui.div('cfg-sec-title', '正在补齐（只写项目内）'));
      const step = ui.hint('等待第一条进度…');
      box.appendChild(step);
      const cancel = btn('取消作业', 'btn btn-block');
      cancel.onclick = async () => {
        try { await api('DELETE', '/api/setup/job'); c.setMsg('已请求取消，等作业收尾…'); }
        catch (e) { c.setMsg('取消失败：' + e.message, true); }
      };
      box.appendChild(cancel);
      let since = (st.job && st.job.seq) || 0;
      (async function poll() {
        for (;;) {
          let now = null;
          try { now = await api('GET', '/api/setup/status?since=' + since + '&wait=1'); }
          catch (e) { c.setMsg('读进度失败：' + e.message, true); return; }
          const job = now.job || {};
          if ((job.seq || 0) > since) since = job.seq;
          const lines = job.lines || [];
          log.textContent = lines.join('\n');
          if (lines.length) step.textContent = '现在：' + lines[lines.length - 1];
          if (!job.running) {
            if (job.error) {
              c.setMsg('补齐失败：' + job.error, true);
              step.textContent = '失败：' + job.error;
              return;
            }
            done(now);
            return;
          }
          c.setMsg('正在补齐…（可以先关掉这个窗，作业会继续跑；再打开还能接着看）');
        }
      })();
    }

    function done(st) {
      const left = Array.isArray(st.pending) ? st.pending : [];
      c.setMsg(left.length ? '作业结束了，但还有没装上的：' + left.join('、') : '补齐完成：依赖都齐了');
      box.innerHTML = '';
      const note = doc.createElement('div'); note.className = 'cfg-hint ok';
      // 生效时机由后端保证（补齐完即按新状态判定，下一次起 guest 就用新的共享档）：这里只说结论。
      note.textContent = setupCopy.applied;
      box.appendChild(note);
      const again = btn('关闭', 'btn btn-block'); again.onclick = finish;
      box.appendChild(again);
    }

    load();
  }, true);
}

/// 结构化诊断 → 中文（呈现层文案，不进提示词册）。
function diagnosisText(d) {
  if (!d || typeof d !== 'object') return String(d);
  if (d.Missing) return setupCopy.missing(d.Missing);
  if (d.Ambiguous) return setupCopy.ambiguous(d.Ambiguous);
  if (d.UnknownPin) return setupCopy.unknownPin(d.UnknownPin);
  if (d.Conflict) {
    return '运行包 ' + d.Conflict.a + ' 与 ' + d.Conflict.b + ' 都要写进 ' + d.Conflict.path +
      '：装配会互相覆盖，换版本或去掉其中一个。';
  }
  if (d.NotForTarget) return setupCopy.notForTarget(d.NotForTarget);
  if (d.NoBin) return setupCopy.noBin(d.NoBin);
  if (d.Path) {
    return '运行包 PATH 合成失败：' + d.Path.why;
  }
  if (d.MissingEntry) return setupCopy.missingEntry(d.MissingEntry);
  return JSON.stringify(d);
}
