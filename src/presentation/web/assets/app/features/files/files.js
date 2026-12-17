/* 目的：把本地文件上传进当前会话的 work/：选择、命名、重名替换与失败提示。
 * 管：上传交互与 /api/sessions/{sid}/files 的调用；filesCache 记每个会话的文件清单。
 * 不管：输入区的 @ 菜单渲染、上传后的全局刷新（经 app.refreshState）。
 * 联动：侧栏的上传按钮、模块与服务页、向导都调用 pickUploadFile。
 */
let doc, api, ui, app;
let btn, textInput, field;
/** 挂载：把本功能的入口登记到 app；跨功能调用一律经 app 晚绑定。 */
export function mount(root, deps) {
  ({ doc, api, ui, app } = deps);
  ({ btn, textInput, field } = ui);
  Object.assign(root, { filesCache, pickUploadFile, suggestAltName, sendUpload, conflictUpload, renameUpload });
}
/* ---------- 输入框 @ 引用（工作区 / 沙箱里的文件） ---------- */
/* 数据 = GET /api/sessions/{sid}/files，按会话缓存；上传成功即失效；切换会话即清菜单。
 * 菜单只列已存在的文件（上传仍走输入区那个 ＋ 按钮）；前端只负责**插入与渲染**，
 * 不做任何路径改写——@work:… / @sandbox:… 由核心在入转录前改写成 work:/… / sandbox:/…。 */
const filesCache = new Map();

/* ---------- 上传文件到本次工作的 work/ ---------- */
/* 分片可续传：upload_begin → upload_chunk（按 offset 续传）→ upload_finish；同名不静默覆盖。 */
/* 文件选择器按需创建：模块求值时 document 还没注入（mount 时才拿到）。 */
let uploadPicker = null;
function ensurePicker() {
  if (uploadPicker) return uploadPicker;
  const picker = doc.createElement('input');
  picker.type = 'file';
  picker.addEventListener('change', () => {
    const f = picker.files && picker.files[0];
    if (!f) return;
    const s = app.activeSession();
    if (!s) { ui.notice('还不能上传', '先打开或新建一个工作，再上传文件到它的 work/。'); picker.value = ''; return; }
    (async () => {
      try {
        const r = await startUpload(s.sid, f.name, f, false);
        if (r.conflict) {
          conflictUpload(s.sid, f.name, f, r.uploadId);
        } else {
          filesCache.delete(s.sid); // 文件清单变了，@ 菜单下次重拉
          app.loadWork(s.sid, true);
          ui.toast('ok', '已上传到 work/：' + f.name);
        }
      } catch (err) {
        ui.notice('操作失败', err.message, 'err');
      }
      picker.value = '';
    })();
  });
  uploadPicker = picker;
  return picker;
}

function pickUploadFile() { ensurePicker().click(); }

/* a.txt -> a-2.txt（用于「改名」建议） */
function suggestAltName(name) {
  const dot = name.lastIndexOf('.');
  if (dot <= 0) return name + '-2';
  return name.slice(0, dot) + '-2' + name.slice(dot);
}

/* 读出一片的 base64：每片只占 FileReader 的这一片内存。 */
function readSliceBase64(blob) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || '').split(',')[1] || '');
    reader.onerror = () => reject(reader.error || new Error('读文件失败'));
    reader.readAsDataURL(blob);
  });
}

/* 把已开好的 upload_id 的剩余分片传完，再 finish；返回 {conflict, uploadId} 或 {done:true}。 */
async function pushUpload(uploadId, file, received, chunkBytes, overwrite) {
  let offset = received || 0;
  const size = file.size;
  const step = Math.max(1, Math.min(chunkBytes || (1024 * 1024), 4 * 1024 * 1024));
  while (offset < size) {
    const end = Math.min(size, offset + step);
    const b64 = await readSliceBase64(file.slice(offset, end));
    try {
      const r = await api('POST', app.commandUrl('upload_chunk'), { upload_id: uploadId, offset, data_base64: b64 });
      offset = r.received;
    } catch (err) {
      // 网络中断 / 错位后先查服务端进度，能续就从 received 接着传。
      const st = await api('POST', app.commandUrl('upload_status'), { upload_id: uploadId });
      if (st.received > offset) { offset = st.received; continue; }
      throw err;
    }
  }
  const fin = await api('POST', app.commandUrl('upload_finish'), { upload_id: uploadId, overwrite: !!overwrite });
  if (fin.uploaded === false) return { conflict: true, uploadId };
  return { done: true };
}

/* 开始一次上传并推完所有分片（overwrite = true 直接覆盖同名）。 */
async function startUpload(sid, name, file, overwrite) {
  const begin = await api('POST', app.commandUrl('upload_begin'), { session_id: sid, name, size: file.size, overwrite: !!overwrite });
  if (begin.uploaded === false) return { conflict: true };
  return pushUpload(begin.upload_id, file, begin.received, begin.chunk_bytes, overwrite);
}

/* 上传已在服务端收齐、但 finish 时撞同名：用同一个 upload_id 改名或覆盖，不必重传。 */
async function finishUpload(sid, uploadId, name, overwrite) {
  try {
    const body = { upload_id: uploadId, overwrite: !!overwrite };
    if (name) body.name = name;
    const r = await api('POST', app.commandUrl('upload_finish'), body);
    if (r.uploaded === false) { ui.notice('同名文件已存在', '目标里已经有这个名字，请改名或确认覆盖。', 'err'); return; }
    filesCache.delete(sid);
    app.loadWork(sid, true);
    ui.toast('ok', '已上传：' + (name || '同名文件已覆盖'));
  } catch (e) { ui.notice('操作失败', e.message, 'err'); }
}

async function sendUpload(sid, name, file, overwrite) {
  try {
    const r = await startUpload(sid, name, file, overwrite);
    if (r.conflict) { conflictUpload(sid, name, file, r.uploadId); return; }
    filesCache.delete(sid); // 文件清单变了，@ 菜单下次重拉
    app.loadWork(sid, true); // 上传 = 一次提交，状态栏的 head 要跟着变
    ui.toast('ok', '已上传：' + name);
  } catch (e) { ui.notice('操作失败', e.message, 'err'); }
}

function conflictUpload(sid, name, file, uploadId) {
  const alt = suggestAltName(name);
  app.choiceModal('文件同名', '本次工作的 work/ 里已有「' + name + '」，怎么办？', [
    ['覆盖', 'btn btn-danger', () => (uploadId ? finishUpload(sid, uploadId, name, true) : sendUpload(sid, name, file, true))],
    ['改名…', 'btn', () => renameUpload(sid, name, file, alt, uploadId)],
    ['取消', 'btn btn-ghost', () => {}],
  ]);
}

function renameUpload(sid, name, file, alt, uploadId) {
  ui.openModal('改文件名上传', (c) => {
    const inp = textInput('新文件名'); inp.value = alt;
    const go = btn('上传', 'btn btn-primary btn-block');
    go.onclick = async () => {
      const v = inp.value.trim();
      if (!v) { c.setMsg('文件名不能为空', true); return; }
      if (uploadId) {
        ui.closeModal();
        await finishUpload(sid, uploadId, v, false);
        return;
      }
      try {
        const r = await startUpload(sid, v, file, false);
        if (r.conflict) { c.setMsg('还是同名，请换一个名字', true); return; }
        filesCache.delete(sid); // 文件清单变了，@ 菜单下次重拉
        app.loadWork(sid, true);
        ui.closeModal(); ui.toast('ok', '已上传：' + v);
      } catch (e) {
        c.setMsg(e.message, true);
      }
    };
    c.body.appendChild(field('文件名', inp));
    c.body.appendChild(go);
  });
}