/* 目的：主区弹层，可叠层（向导 → agent 编辑 → 模块选择器）；closeModal 保持「全关再开一层」的旧语义。
 * 管：层的堆叠顺序、Esc / 点遮罩只关最上面一层、关层时统一退订、共享上下文的 setMsg / close / onRegistryChange / mutate。
 * 不管：各弹层里放什么；登记处写操作的具体 URL 与刷新（经 app.commandUrl / app.refreshState 晚绑定）。
 * 联动：由 app/main.js 装配；关闭判据用 ui/overlays.js 的 bindDismiss，按钮用 ui/buttons.js。 */

let doc, api, ui, app, state;
let btn;
const commandUrl = (...a) => app.commandUrl(...a);
const isConflictCode = (e) => !!(e && (e.code === 'version_conflict' || e.versionConflict));
const onRegistryChange = (...a) => app.onRegistryChange(...a);
const refreshState = (...a) => app.refreshState(...a);
const refreshDomainState = (...a) => app.refreshDomainState(...a);
const REGISTRY_ACTIONS = new Set(['upsert_provider', 'remove_provider', 'upsert_model', 'remove_model', 'set_core_model', 'probe_model_tools', 'upsert_agent', 'remove_agent', 'set_settings']);
const MODULE_ACTIONS = new Set(['set_module_enabled', 'set_service_enabled', 'set_module_config', 'reset_module_config', 'trust_module', 'untrust_module']);
const RESIDENTS_ACTIONS = new Set(['control_resident', 'upsert_mcp_connection', 'remove_mcp_connection', 'control_mcp_connection']);
const $ = (sel) => doc.querySelector(sel);

let modalLayers = [];

function detachNode(n) {
  if (!n) return;
  if (n.parentNode && n.parentNode.removeChild) n.parentNode.removeChild(n);
  else if (typeof n.remove === 'function') n.remove();
}

/** 关掉这一层及其上面的所有层；closeModal 就是从最底层开始关。 */
function closeModalLayer(layer) {
  const at = modalLayers.indexOf(layer);
  if (at < 0) return;
  while (modalLayers.length > at) {
    const top = modalLayers.pop();
    if (top.unbind) top.unbind();
    for (const off of top.disposers.splice(0)) {
      try { off(); } catch (e) { console.warn("退订失败：", e); }
    }
    detachNode(top.overlay);
  }
  const root = $('#modal-root');
  if (!modalLayers.length) {
    root.innerHTML = '';
    root.className = 'modal-root';
  }
}

/** 关掉所有弹层（原有 closeModal 的语义）。 */
function closeModal() {
  if (!modalLayers.length) {
    const root = $('#modal-root');
    if (root) { root.innerHTML = ''; root.className = 'modal-root'; }
    return;
  }
  closeModalLayer(modalLayers[0]);
}

/** 叠一层（没有下层时就是普通弹层）。返回的 ctx.close 只关自己这一层。 */
function openModalLayer(title, build, wide) {
  const root = $('#modal-root');
  root.className = 'modal-root open';
  const overlay = doc.createElement('div'); overlay.className = 'modal-overlay';
  const panel = doc.createElement('div'); panel.className = 'modal-panel' + (wide ? ' wide' : '');
  const head = doc.createElement('div'); head.className = 'modal-head';
  const h = doc.createElement('div'); h.className = 'modal-title'; h.textContent = title;
  const close = ui.iconButton({ icon: 'close', label: '关闭', cls: 'modal-close' });
  const layer = { overlay, disposers: [], unbind: null };
  const closeThis = () => closeModalLayer(layer);
  close.onclick = closeThis;
  head.appendChild(h); head.appendChild(close);
  const body = doc.createElement('div'); body.className = 'modal-body';
  const msg = doc.createElement('div'); msg.className = 'modal-msg';
  // 操作区固定在弹层底部：正文再长也不把「创建」推到首屏之外。
  const foot = doc.createElement('div'); foot.className = 'modal-foot';
  panel.appendChild(head); panel.appendChild(body); panel.appendChild(msg); panel.appendChild(foot);
  overlay.appendChild(panel);
  root.appendChild(overlay);
  layer.unbind = ui.bindDismiss(overlay, panel, closeThis);
  modalLayers.push(layer);
  const ctx = {
    body,
    foot,
    // 视图打开时的基线版本：必须与当前显示的控件数据同源；外部更新不同步这里的版本，旧控件保存只能冲突。
    formDirty: false,
    registryBase: { version: state.registryVersion, error: state.registryError },
    modulesBase: { version: state.modulesVersion, error: state.modulesError },
    residentsBase: { version: state.residentsVersion, error: state.residentsError },
    captureRegistryVersion: () => state.registryVersion,
    captureModulesVersion: () => state.modulesVersion,
    syncRegistryBaseline: () => { ctx.registryBase = { version: state.registryVersion, error: state.registryError }; return ctx.registryBase; },
    syncModulesBaseline: () => { ctx.modulesBase = { version: state.modulesVersion, error: state.modulesError }; return ctx.modulesBase; },
    syncResidentsBaseline: () => { ctx.residentsBase = { version: state.residentsVersion, error: state.residentsError }; return ctx.residentsBase; },
    lastFailed: null,
    conflictReloads: [],
    registerConflictReload: (fn, actions) => { ctx.conflictReloads.push({ fn, actions: actions || null }); },
    setMsg: (t, isErr) => {
      msg.textContent = t || '';
      msg.className = isErr ? 'modal-msg err' : 'modal-msg';
      if (isErr && ctx.lastFailed) {
        const reloadBtn = doc.createElement('button');
        reloadBtn.type = 'button';
        reloadBtn.className = 'btn conflict-reload-btn';
        reloadBtn.textContent = '重新读取最新数据';
        reloadBtn.onclick = () => { ctx.resolveConflict().catch(() => {}); };
        msg.appendChild(reloadBtn);
      }
    },
    close: closeThis,
    // 订阅登记处变化；关层时统一退订。
    onRegistryChange: (fn) => {
      const off = onRegistryChange(fn);
      layer.disposers.push(off);
      return off;
    },
    onModulesChange: (fn) => {
      const off = app.onModulesChange ? app.onModulesChange(fn) : () => {};
      layer.disposers.push(off);
      return off;
    },
    // 动作写入口：登记处 / 模块动作自动带视图基线 expected_version；成功后只按域刷新。
    mutate: async (action, rawBody) => {
      let body = rawBody;
      const residentAction = action === 'control_resident'
        ? !!(body && (body.action === 'approve' || body.action === 'keep_old'))
        : RESIDENTS_ACTIONS.has(action);
      const moduleAction = (MODULE_ACTIONS.has(action)
        && !(action === 'control_resident' && residentAction))
        || (action === 'control_resident' && body && (body.action === 'enable' || body.action === 'disable'));
      if (REGISTRY_ACTIONS.has(action)) {
        if (state.registryError) {
          const err = new Error('登记处配置非法，写动作已停用：请先修复配置并刷新（' + state.registryError + '）');
          throw err;
        }
        if (body && typeof body === 'object' && body.expected_version === undefined) {
          body = { ...body, expected_version: ctx.registryBase.version };
        }
      } else if (residentAction) {
        if (state.residentsError) {
          const err = new Error('常驻服务 / MCP 连接定义非法，写动作已停用：请先修复配置并刷新（' + state.residentsError + '）');
          throw err;
        }
        if (body && typeof body === 'object' && body.expected_version === undefined) {
          body = { ...body, expected_version: ctx.residentsBase.version };
        }
      } else if (moduleAction) {
        if (state.modulesError) {
          const err = new Error('模块清单 / 状态文件非法，写动作已停用：请先修复配置并刷新（' + state.modulesError + '）');
          throw err;
        }
        if (body && typeof body === 'object' && body.expected_version === undefined) {
          body = { ...body, expected_version: ctx.modulesBase.version };
        }
      }
      try {
        const out = await api('POST', commandUrl(action), body);
        ctx.lastFailed = null;
        // 成功只刷新域；基线何时前移由持有“已重填控件”的表单决定（这里不凭版本号静默前移）。
        if (refreshDomainState) { try { await refreshDomainState(); } catch { /* refresh failed */ } }
        else { try { await refreshState(); } catch { /* refresh failed */ } }
        return out;
      } catch (e) {
        if (isConflictCode(e)) {
          // 不保存旧 body、不自动重提：刷新新数据后由用户重新确认（或由表单重填控件后再次手点保存）。
          ctx.lastFailed = { action };
          if (refreshDomainState) { try { await refreshDomainState(); } catch { /* 刷新失败由下一次兜底重试 */ } }
          e.versionConflict = true;
        }
        throw e;
      }
    },
    resolveConflict: async () => {
      const failed = ctx.lastFailed;
      if (!failed) return null;
      ctx.lastFailed = null;
      ctx.setMsg('正在读取最新数据…');
      if (refreshDomainState) { try { await refreshDomainState(); } catch { /* 继续用已有状态 */ } }
      const hits = ctx.conflictReloads.filter((r) => !r.actions || r.actions.indexOf(failed.action) >= 0);
      if (hits.length) {
        try {
          for (const h of hits) await h.fn();
          ctx.setMsg('已加载最新数据，请重新确认后再保存');
        } catch (e) { ctx.setMsg('读取最新数据失败：' + e.message, true); throw e; }
      } else {
        // 没有完整重填路径的弹层：关闭旧表单，用户重新打开时以新快照渲染；绝不重放旧内容。
        ctx.close();
      }
      return null;
    },
  };
  const markDirty = () => { ctx.formDirty = true; };
  if (body.addEventListener) {
    body.addEventListener('input', markDirty);
    body.addEventListener('change', markDirty);
    body.addEventListener('click', markDirty);
  }

  build(ctx);
  return ctx;
}

/** 开一层新的主弹层（保留原有替换语义）。 */
function openModal(title, build, wide) {
  closeModal();
  return openModalLayer(title, build, wide);
}

export function mount(root, deps) {
  ({ doc, api, ui, app, state } = deps);
  btn = ui.btn;
  Object.defineProperty(root, "modalLayers", { get: () => modalLayers, configurable: true, enumerable: true });
  Object.assign(root, { detachNode, closeModalLayer, closeModal, openModalLayer, openModal });
}
