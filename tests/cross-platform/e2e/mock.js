// 一次性 e2e 假供应商：按提示词内容决定回哪种信封（shell + filetools / 外部工具 / 讨论 / 回报 / 推荐 / 代拟 / 验收 / 回环中继对照）。
// 路径模型：核心会把"真实根目录"渲染进系统提示词，所以这里**从提示词里解析出根**再用（不在夹具里写死机器路径）。
// 支持流式（j.stream）与非流式。
const http = require('http');
/** MCP 夹具算的那个摘要：服务真算一遍，夹具只原样转述（驱动据此断言"发言带回了回执"）。 */
const SHA_SOLOMNI = require('crypto').createHash('sha256').update('solomni').digest('hex');
/** 供应商这一侧看到的最后一条请求的消息形状：驱动据此断言"发回去的历史是不是协议形状"。 */
let lastSeen = null;
/** 返工会话里验收被调用的次数（第一次 fail，之后 pass）。 */
// 返工会话的"第一次验收"按**这一次方案**记（方案文本带 #序号）：驱动重试/多次调用都不会把它用掉。
const reworkSeen = new Set();
let planSeq = 0;
// 端口可指定：本机可能残留上一次跑的假供应商占着固定端口，新进程起不来而驱动仍打到旧的。
const PORT = Number(process.env.E2E_MOCK_PORT || 8397);
/** 回环中继对照组的命中账：按驱动给的标记计数，陈旧标记不算本次命中（驱动读 /__relay 对账）。 */
const relayHits = new Map();

/** 容器内的回环探测脚本：分别连「产品在听的端口」与「假供应商的端口」，各打一个单词结论。
 *  四种形状各有含义：`MARK` = 拿到了带标记的应答；`DATA` = 连上了也答了，但应答不是标记；
 *  `CLOSED` = 连上就被关（**宿主侧 REFUSE 的签名**：容器侧先按清单 bind，宿主校验不过才关连接）；
 *  `ERR` = 连不上（端口没进清单时的签名，容器内根本没人 bind 它）。
 *  为什么不靠退出码：拒绝发生在宿主拨号之前，命令行本身照样正常结束（与 tests/linux/probes/relay.rs 同一口径）。
 *  参数：`product` / `control` 是两个端口号，`nonce` 是驱动这次的标记，`win` 按宿主分平台语法。 */
function relayProbe(product, control, nonce, win) {
  const hit = '/__relay-hit?n=' + nonce;
  if (win) {
    // Windows 容器里的 shell 是 PowerShell：原生 socket 手发一次 HTTP 请求，别依赖外部命令在场。
    return (
      'function P($p){ try { $c=New-Object System.Net.Sockets.TcpClient("127.0.0.2",$p);' +
      ' $s=$c.GetStream(); $q=[Text.Encoding]::ASCII.GetBytes("GET ' + hit + ' HTTP/1.1`r`nHost: relay`r`n`r`n");' +
      ' $s.Write($q,0,$q.Length); $b=New-Object byte[] 256; $r=$s.Read($b,0,256);' +
      ' if($r -le 0){"CLOSED"} elseif([Text.Encoding]::ASCII.GetString($b,0,$r).Contains("RELAY-CONTROL-MARK")){"MARK"} else{"DATA"} }' +
      ' catch {"ERR"} }; "RELAY product=" + (P ' + product + ') + " control=" + (P ' + control + ')'
    );
  }
  // 容器里有系统解释器（只读基线 + 工具链授予），与 Linux 中继探针一样走 python3 -I 之外的 -c 内联。
  const py = [
    'import socket',
    'def probe(port):',
    '    try:',
    '        s = socket.create_connection(("127.0.0.2", port), 6)',
    '        s.sendall(b"GET ' + hit + ' HTTP/1.1\\r\\nHost: relay\\r\\n\\r\\n")',
    '        d = s.recv(256)',
    '        if not d:',
    '            return "CLOSED"',
    '        return "MARK" if b"RELAY-CONTROL-MARK" in d else "DATA"',
    '    except OSError:',
    '        return "ERR"',
    'print("RELAY product=" + probe(' + product + ') + " control=" + probe(' + control + '))',
  ].join('\n');
  return "python3 -I -c '" + py + "'";
}

http.createServer((req, res) => {
  if (req.url.includes('/__relay-hit')) {
    // 这一条只由**容器里那次探测**打到（假供应商不对核心暴露这个路径），计数就是中继的 accept。
    const nonce = (req.url.match(/n=([\w-]+)/) || [])[1] || '';
    relayHits.set(nonce, (relayHits.get(nonce) || 0) + 1);
    res.setHeader('Content-Type', 'text/plain; charset=utf-8');
    res.end('RELAY-CONTROL-MARK ' + nonce + '\n');
    return;
  }
  if (req.url.includes('/__relay')) {
    res.setHeader('Content-Type', 'application/json');
    res.end(JSON.stringify({ hits: Object.fromEntries(relayHits) }));
    return;
  }
  if (req.url.includes('/__seen')) {
    res.setHeader('Content-Type', 'application/json');
    res.end(JSON.stringify(lastSeen || {}));
    return;
  }
  if (req.url.includes('/models')) {
    res.setHeader('Content-Type', 'application/json');
    res.end(JSON.stringify({ data: [{ id: 'm1' }, { id: 'm2' }] }));
    return;
  }
  let body = '';
  // 请求体按 UTF-8 **流式解码**：直接对每个 Buffer 分片做 toString 会把跨分片的多字节字符劈成 U+FFFD
  // （真工具链的 `[工具结果]` 前缀因此偶发损坏，夹具按结果条数推进会走错步）。
  req.setEncoding('utf8');
  req.on('data', (d) => (body += d));
  req.on('end', () => {
    let j = null;
    try {
      j = JSON.parse(body);
    } catch (e) {
      res.statusCode = 400;
      res.end('{}');
      return;
    }
    const msgs = j.messages || [];
    // 供应商看到的是**全部** system 消息：会话身份（工作环境）在前，工具面按回合注入在后。
    const sys = msgs.filter((m) => m.role === 'system').map((m) => m.content || '').join('\n');
    const user = ((msgs.filter((m) => m.role === 'user').pop()) || {}).content || '';
    // 整段对话里的用户消息：工具循环的后续轮里，任务原话已不在最后一条，只有从整段里才看得见。
    const allUser = msgs.filter((m) => m.role === 'user').map((m) => m.content || '').join('\n');
    // 从系统提示词里取真实根目录（工作环境块里固定有两行：共享区 / 沙箱）
    const workRoot = (sys.match(/共享工作区(?:（[^）\n]*）)?：([^\n]+)/) || [])[1];
    const sandboxRoot = (sys.match(/你的沙箱(?:（[^）\n]*）)?：([^\n]+)/) || [])[1];
    // 已经跑过工具（手写信封走用户消息，原生通道走 role=tool 的结果消息）。
    const sawToolResult = msgs.some((m) => m.role === 'tool') || user.includes('[工具结果]');
    // 带工具声明、且声明的是探针工具 = 工具调用支持探测（不带声明的那条走普通分支，所以这里只在有 tools 时成立）。
    const wantsPing = (j.tools || []).some((t) => t && t.function && t.function.name === 'solomni_ping');
    let content;
    /** 原生工具调用：给了它就用结构化槽位回（而不是 content）。 */
    let calls = null;
    /** 角色工具/核心操作的信封：核心只从**工具调用**里取载荷，正文里手写 JSON 不算调用。 */
    const env = (name, args) => JSON.stringify({ type: 'tool', name, args });
    if (wantsPing) {
      calls = [{ id: 'call_probe', type: 'function', function: { name: 'solomni_ping', arguments: '{}' } }];
    } else if (user.includes('受控端点') && sys.includes('【工作环境】')) {
      if (!sawToolResult) {
        content = JSON.stringify({ type: 'tool', calls: [{ name: 'shell', args: { command: 'solomni work status --json', timeout_secs: 30 } }] });
      } else {
        content = JSON.stringify({ type: 'say', text: '端点验完了' });
      }
    } else if (sys.includes('【工作环境】') && user.includes('原生多调用') && !sawToolResult) {
      // 原生通道：一次回复里给**两个** shell 调用（各经 solomni filetools 新建一个文件）——
      // 验证协议形状与"一条助手消息 + N 条结果"。
      calls = [
        { id: 'call_a', type: 'function', function: { name: 'shell', arguments: JSON.stringify({ command: "solomni filetools write native-a.txt --content '第一个' --json", timeout_secs: 30 }) } },
        { id: 'call_b', type: 'function', function: { name: 'shell', arguments: JSON.stringify({ command: "solomni filetools write native-b.txt --content '第二个' --json", timeout_secs: 30 }) } },
      ];
    } else if (user.includes('单 agent（')) {
      // 一次性推荐（单 agent 模式）与代拟共用 `slate` 协议；两者只差编排模式那一段。
      content = env('slate', { picks: [{ agent: '双子', why: '它正合适' }] });
    } else if (user.includes('协作（若干')) {
      // 代拟（协作模式）：复用项 + 组装项各一条。
      content = env('slate', {
        picks: [
          { agent: '单兵', why: '单人够用' },
          { name: '新助手', modules: ['research'], model: 'm1', why: '补上调研' },
        ],
      });
    } else if (user.includes('== 在等用户定的事 ==')) {
      // 用户对裁决的回应：判他的意图明确了吗（假供应商一律判"明确"，让流程能收尾）。
      content = env('verdict', { clear: true, why: '他说得很明确，照他说的开工。' });
    } else if (user.includes('== 讨论至今 ==')) {
      // 讨论轮次的信封按**会话里已经出现的行**路由——状态机验收要按内容构造各种走向。
      // 判据只用转录里的事实（说话人标签 / 轮次标记 / 任务原话），不改产品行为。
      // 判断"这条请求属于哪个 agent"：系统提示词里带该 agent 的全部模块 system，用模块名认。
      // 哪个 agent 在说话：系统提示词里带该 agent 全部模块的 system，用模块特征认（甲=摘要，乙=核对）。
      // 认甲用**模块 id**（系统提示里带模块根目录那行），不要用描述性词：
      // reviewer 的 system 里也有"摘要"（它负责核对摘要），而工具说明里会出现"压缩"之类的通用词——
      // 拿它们当判据都会把乙也认成甲（退场场景于是两人都撤、名单空了）。
      const isJia = sys.includes('summarizer');
      // 到第几轮了：转录里 [轮次 N] 的条数（step 每轮开头推一条）。
      const stepNo = (user.match(/\[轮次 (\d+)\]/g) || []).length;
      const say = (t) => JSON.stringify({ type: 'say', text: t });
      const agree = () => JSON.stringify({ type: 'agree', text: '同意' });
      if (user.includes('上限')) {
        // 谁都不 agree：一路 say 到轮次上限（MAX_ROUNDS=6）。
        content = say('再议一轮');
      } else if (user.includes('退场')) {
        // 甲在第一轮 step 退场；此后它不该再被询问（再被问到 = leave 不可逆被破坏）。
        content = isJia && stepNo <= 1 ? JSON.stringify({ type: 'leave', text: '我撤了' }) : agree();
      } else if (user.includes('提问')) {
        // 甲在第一步请教用户；回答之后（stepNo >= 2）直接同意，让这一段收敛。
        // 不写"等你定"：用户已经答了，继续不收敛会把这一段拖到轮次上限。
        content = isJia && stepNo <= 1 ? JSON.stringify({ type: 'ask', text: '用哪个方案？' }) : agree();
      } else if (user.includes('不收敛')) {
        // 首轮：甲说、乙同意 → 有人同意但没全票，不该收敛；次轮甲也同意才收敛。
        content = isJia ? (stepNo <= 1 ? say('我还有意见') : agree()) : agree();
      } else {
        content = agree();
      }
    } else if (user.includes('讨论全文：')) {
      // 讨论收敛后，核心代理把它写成**需求**（讨论段的产物 = 执行段的需求）。
      // 夹具从成员发言里取出任务原话带过去：后面的走向判定（如「返工：第一次验收不过」）才看得见——
      // 拿不到任务原话，执行段就只会拿到一句泛泛的总结，返工场景会被判成一次通过。
      const m = user.match(/我建议直接动手｜([^\n]+)/);
      content = '结论：' + (m ? m[1].trim() : '把事做完') + '；做完写清结果。';
    } else if (user.includes('== 用户需求 ==')) {
      // 把任务原话带进首轮发言：后续轮次的 step 提示**只带转录、不带任务**，
      // 夹具要按会话构造走向，就得让关键字留在转录里（只用转录事实，不改产品行为）。
      const task = (user.split('== 用户需求 ==')[1] || '').trim().split('\n')[0].trim();
      content = JSON.stringify({ type: 'say', text: '我建议直接动手｜' + task });
    } else if (user.includes('== 你的任务 ==')) {
      // 回报本身也是一次工具调用：核心回灌结果后会再问一次，那一次用**纯正文**收尾（无信封 = 这一轮到此为止）。
      content = sawToolResult
        ? '回报已经交了。'
        : env('submit_report', { summary: '做完了', changes: '无外部影响', open: '' });
    } else if (user.includes('产出：')) {
      // **节点级验收**：逐节点判"够不够当前目标"。夹具一律判过（要验不通过另设场景）。
      content = env('node_verdict', {
        // 节点序号由核心按阶段派生（n1-1）；判定必须落到这些 id 上。
        verdicts: [{ node: 'n1-1', ok: true, note: '够用' }],
        advice: '我建议放行：产出够用。',
      });
    } else if (user.includes('== 方案 ==')) {
      // 返工会话：第一次验收给 fail（定向返工），之后给 pass——用来验"fail → 返工 → 重验 → 交付"闭环。
      // 只认**带序号的返工方案**（只有"返工场景"有）：不能拿"提示词里出现返工"当判据——
      // 工具说明里就写着"返工建议"，凡核心请求都会带上它（这是本夹具自己踩过的坑）。
      const stamp = (user.match(/方案：返工一次 #(\d+)/) || [])[1];
      if (stamp && !reworkSeen.has(stamp)) {
        reworkSeen.add(stamp);
        // 第一次验收没过，并**指名**要返工的节点 id（结构化字段，不是人名）。
        content = env('checklist', {
          items: [{ item: '方案条目', status: 'fail', evidence: '回报', reason: '还差一步', rework: 'n1-1' }],
        });
      } else {
        content = env('checklist', { items: [{ item: '方案条目', status: 'pass', evidence: '回报' }] });
      }
    } else if (user.includes('== 讨论转录 ==')) {
      // 按**用户提示词里的标记**路由，不按工具说明里的措辞：成员与核心的系统提示都会列工具说明，
      // 拿"逐节点核对/总结讨论"这类词当判据会把别的请求也认成核心操作（工具总表一加工具就撞）。
      // 核心整理的回执是**结构化任务链**（plan + nodes）：形状见 prompts/ops/planning.yaml。
  // 负责人要取**提示词里给的名单**（退场场景下甲已不在名单里，写死甲会被自洽门禁如实挡下）。
  const ulines = user.split('\n');
  const ridx = ulines.findIndex((l) => l.includes('名单'));
  const rosterLine = ridx >= 0 ? (ulines[ridx + 1] || '').trim() : '';
  const who = rosterLine.split('、').map((s) => s.trim()).filter(Boolean)[0] || '甲';

  // 判据取**任务原文**（"返工：第一次验收不过"）：只写"返工"会连云工具相那条场景的整理提示词也命中，
  // 于是它被派了个"方案：返工一次"、总验收必然 fail → 那条场景白等一次暂停（曾白等 90 秒）。
  content = user.includes('返工：第一次验收不过')
    ? env('plan', { plan: '方案：返工一次 #' + (++planSeq), advice: '我建议批准：返工一次就能过。', nodes: [{ id: 'n1', title: '返工一次', objective: '把事重做一遍', assignee: who, deps: [] }] })
    : env('plan', { plan: '方案：一次把事情做完', advice: '我建议现在开工：三件产物都能一次做完。', nodes: [{ id: 'n1', title: '做完', objective: '把事做完', assignee: who, deps: [] }] });
    } else if (sys.includes('harvest') && allUser.includes('真工具链路')) {
      // 真工具链路：按**整段对话里**已经收到的工具结果条数决定下一个调用（真进程、真三语言模块）。
      // 当前模型：首次 work_add 把 main 检出进沙箱并暂存资料；产物写沙箱，经 work_add 暂存、work_commit 记进会话分支，再 work_push 发布。
      const s = sandboxRoot || '';
      const n = (allUser.match(/\[工具结果\]/g) || []).length;
      if (n === 0) {
        // 图片 / 视频与文本走同一次检出暂存：共享区按字节资产处理。
        content = env('work_add', { paths: ['甲.md', '乙.md', 'cover.png', 'clip.mp4'] });
      } else if (n === 1) {
        content = JSON.stringify({ type: 'tool', module: 'harvest', name: 'scan', args: { root: s, out: s + '/corpus.jsonl' } });
      } else if (n === 2) {
        // render 是 JS 写的（node 工具进程）：容器围栏下它要靠解释器基线的 realpath 开关才起得来。
        content = JSON.stringify({ type: 'tool', module: 'render', name: 'report', args: { corpus: s + '/corpus.jsonl', out: s + '/report.html', title: '资料报告' } });
      } else if (n === 3) {
        content = JSON.stringify({ type: 'tool', module: 'indexer', name: 'build', args: { corpus: s + '/corpus.jsonl', out: s + '/index.bin' } });
      } else if (n === 4) {
        content = JSON.stringify({ type: 'tool', module: 'indexer', name: 'query', args: { index: s + '/index.bin', q: '检索' } });
      } else if (n === 5) {
        content = env('work_add', { paths: ['corpus.jsonl', 'report.html', 'index.bin'] });
      } else if (n === 6) {
        content = env('work_commit', { message: '语料、报告与索引' });
      } else if (n === 7) {
        content = env('work_push', {});
      } else if (n === 8) {
        content = env('submit_report', { summary: '语料、报告与索引都做好了', changes: 'corpus.jsonl、report.html 与 index.bin', open: '' });
      } else {
        content = '回报已经交了。';
      }
    } else if (sys.includes('mcp-toolbox') && allUser.includes('MCP 工具箱')) {
      // MCP 常驻服务（L4）：操作以「模块 + 服务名.操作名」寻址；回执来自真进程，夹具只转述。
      // 工具卡只给 id 与摘要，**参数契约按需向 tool_help 要**（不再假设它常驻系统提示词）。
      // 模型必须先查 help 看到 text 的说明，再调真服务；收尾用纯正文把服务给的摘要原样念回来。
      if (!allUser.includes('要摘要的文本')) {
        content = env('tool_help', { id: 'mcp-toolbox.toolbox.sha256' });
      } else if (!allUser.includes(SHA_SOLOMNI)) {
        content = JSON.stringify({ type: 'tool', module: 'mcp-toolbox', name: 'toolbox.sha256', args: { text: 'solomni' } });
      } else {
        content = '服务算出的摘要：' + SHA_SOLOMNI;
      }
    } else if (sys.includes('你是核心代理')) {
      // 代理模式（T5 旅程）：核心代用户挑人 → 建子工作 → 转达，最后收尾。
      // 本场景排在"探针判支持原生"之后，所以用**原生**工具调用槽位（不是正文里的手写信封）。
      const nTools = msgs.filter((m) => m.role === 'tool').length;
      const toolText = msgs.filter((m) => m.role === 'tool').map((m) => m.content || '').join('\n');
      const child = (toolText.match(/"session":"([^"]+)"/) || [])[1];
      const call = (name, args) => [{ id: 'agency_' + name, type: 'function', function: { name, arguments: JSON.stringify(args) } }];
      if (nTools === 0) {
        calls = call('catalog_agents', { scope: 'all' });
      } else if (nTools === 1) {
        // 建会话 = 建 + 写开头 + 开工：task 就是它的第一句（不再另发一条消息）。
        calls = call('create_session', {
          kind: 'single',
          agents: [{ ref: '代甲' }],
          sandbox: { policy: 'host', params: {}, pins: {} },
          task: '把这件事做完',
          request_id: 'agency-1',
        });
      } else {
        content = '子工作已经开工，我盯着它。';
      }
    } else if (allUser.includes('虚拟机档外部工作区')) {
      // 虚拟机档 + 外部工作区（**真机会话**，默认不跑）：按本轮已收到的工具结果数推进。
      // workRoot / sandboxRoot 都是**系统提示词里给的 guest 写法**（与挂载点走同一座路径桥）——
      // 外部根在 guest 的挂载树里，所以路径只能用 workRoot 拼出来的那个。
      // 四步各钉一条判据（挂载根与按次允许集的关系见 docs/vm/README.md 的「稳定挂载根」）：
      //   ① shell 读外部根**必须被拒**——共享主副本不进 shell 的按次允许集，与本机档同形；
      //   ② wsprobe 读外部根**必须成功**——它声明了 fs.read: workspace，读到 marker 才证明外部根真挂进 guest；
      //   ③ wsprobe 写外部根**必须被拒**——共享区对围栏进程只读；
      //   ④ shell 写私沙**必须成功**——写回落回宿主的会话树。
      let boundary = -1;
      for (let i = 0; i < msgs.length; i++) if (msgs[i].role === 'user') boundary = i;
      const n = msgs.slice(boundary + 1).filter((m) => m.role === 'tool').length;
      const w = workRoot || '';
      const call = (id, name, args) => [{ id, type: 'function', function: { name, arguments: JSON.stringify(args) } }];
      // standard 只声明核心与元工具；模块工具经 tool_call 网关走真实 canonical id。
      const toolCall = (id, canonical, args) => call(id, 'tool_call', { id: canonical, args });
      if (!w) {
        content = JSON.stringify({ type: 'say', text: '没从系统提示词里取到共享区根（guest 写法）' });
      } else if (n === 0) {
        // shell 读外部根被拒：命令自己把 errno 打出来（EACCES=13），与没挂上的 ENOENT 分得开；
        // 仍经 shell 工具执行，所以验的是 shell 围栏里的按次允许集。
        const py = [
          'import errno,sys',
          'p=sys.argv[1]',
          'try:',
          '    open(p).read()',
          'except OSError as e:',
          '    sys.stderr.write("%s: %s (errno=%s %s)\\n" % (p, e.strerror, e.errno, errno.errorcode.get(e.errno, "?")))',
          '    sys.exit(1)',
        ].join('\n');
        const target = "'" + (w + '/marker.txt').replace(/'/g, "'\\''") + "'";
        calls = call('call_ext_denied', 'shell', {
          command: "python3 -c '" + py + "' " + target,
          timeout_secs: 30,
        });
      } else if (n === 1) {
        calls = toolCall('call_ext_read', 'wsprobe.probe', { path: w + '/marker.txt' });
      } else if (n === 2) {
        calls = toolCall('call_ext_deny', 'wsprobe.probe', { path: w + '/deny.txt', content: 'DENIED\n' });
      } else if (n === 3) {
        // 私沙（会话树）可写：写回宿主要落在 session/<名>/<agent>/ 下。
        calls = call('call_ext_priv', 'shell', {
          command: "printf 'VM-EXT-PRIV-OK\\n' > ext-priv.txt && printf 'VM-EXT-PRIV-OK\\n'",
          timeout_secs: 30,
        });
      } else {
        content = JSON.stringify({ type: 'say', text: '外部工作区与私沙都验完了' });
      }
    } else if (user.includes('虚拟机档后台进程') || user.includes('虚拟机档取消')) {
      // 虚拟机档的真机两段（通道是原生 tool_calls）：
      //   后台进程：留一个存活很久的进程就返回，核心随即空闲——诊断这才读得到它；
      //   取消：一条要跑很久的 shell，驱动在它跑着的时候按「停止」，看 guest 里会不会留孤儿。
      // 按本段已收到的工具结果数决定发哪一步：不能拿 sawToolResult 当门——同段对话里前面几轮的工具结果会让它为真。
      let boundary = -1;
      for (let i = 0; i < msgs.length; i++) {
        if (msgs[i].role === 'user' && !String(msgs[i].content || '').includes('[工具结果]')) boundary = i;
      }
      const ran = msgs.slice(boundary + 1).filter((m) => m.role === 'tool').length;
      const bg = user.includes('虚拟机档后台进程');
      if (ran === 0) {
        calls = [{
          id: bg ? 'call_vm_bg' : 'call_vm_sleep',
          type: 'function',
          function: {
            name: 'shell',
            arguments: JSON.stringify(
              bg
                ? { command: '(sleep 311 >/dev/null 2>&1 </dev/null &) ; echo BG-STARTED', timeout_secs: 30 }
                : { command: "sleep 300; printf 'CANCEL-DONE\\n'", timeout_secs: 600 },
            ),
          },
        }];
      } else {
        content = JSON.stringify({ type: 'say', text: bg ? '后台进程起好了。' : '命令被停止了。' });
      }
    } else if (allUser.includes('回环中继对照')) {
      // 本机回环中继的端到端判据（`container.loopback-relay-product-ports` 的载体）：
      // 端口与标记都由驱动写在用户消息里给，夹具不写死机器值（与 workRoot / sandboxRoot 同一口径）。
      const pProduct = Number((allUser.match(/产品=(\d+)/) || [])[1]);
      const pControl = Number((allUser.match(/中继=(\d+)/) || [])[1]);
      const nonce = (allUser.match(/标记=([\w-]+)/) || [])[1] || '';
      // 排在「跑 shell 的第二轮」之前：同一会话里第二次发言也带着第一次的用户消息，
      // 让本分支自己收口，不靠别的分支替它结束回合。
      if (!sawToolResult && pProduct > 0 && pControl > 0 && nonce) {
        content = JSON.stringify({
          type: 'tool',
          calls: [{
            name: 'shell',
            args: {
              command: relayProbe(pProduct, pControl, nonce, sys.includes('Windows 宿主')),
              timeout_secs: 30,
              local_ports: [pProduct, pControl],
            },
          }],
        });
      } else {
        // 第二轮收尾（端口没解析出来时也走这里，由驱动的参数自证断言判红，不在夹具里静默少发一次调用）。
        content = JSON.stringify({ type: 'say', text: '回环中继验完了' });
      }
    } else if (allUser.includes('打补丁') && sys.includes('【工作环境】')) {
      // 补丁经 shell 调 solomni filetools：按本轮已收到的工具结果数推进——
      //   ① read 拿整文件 version；② 把带 *** Expect 的补丁写成沙箱里的文件；③ patch --file；④ 收尾。
      const PATCH_ORIG = '原始第一行\n原始第二行\n';
      const expect = require('crypto').createHash('sha256').update(PATCH_ORIG, 'utf8').digest('hex');
      const nPatch = (allUser.match(/\[工具结果\]/g) || []).length;
      if (nPatch === 0) {
        content = env('shell', { command: 'solomni filetools read mock-patch.txt --json', timeout_secs: 30 });
      } else if (nPatch === 1) {
        const patchText = [
          '*** Add File: patch-added.txt',
          '补丁新增文件',
          '*** End File',
          '*** Update File: mock-patch.txt',
          '*** Expect: ' + expect,
          '*** SEARCH',
          '原始第一行',
          '原始第二行',
          '*** REPLACE',
          '补丁第一行',
          '补丁第二行「引号、换行、冒号：都不用转义」',
          '*** End File',
          '',
        ].join('\n');
        // .work/bin/solomni.cmd 的 %* 会把多行参数截断：补丁文件用单行 node -e（base64）落盘，
        // 再由 solomni filetools patch --file 读它；改目标文件仍只走 filetools。
        const b64 = Buffer.from(patchText, 'utf8').toString('base64');
        content = env('shell', {
          command: "node -e \"require('fs').writeFileSync('mock.patch', Buffer.from('" + b64 + "','base64'))\"",
          timeout_secs: 30,
        });
      } else if (nPatch === 2) {
        content = env('shell', { command: 'solomni filetools patch --file mock.patch --json', timeout_secs: 30 });
      } else {
        content = JSON.stringify({ type: 'say', text: '补丁打好了。' });
      }
    } else if (sawToolResult && allUser.includes('跑 shell')) {
      // shell 的第二轮：两次调用都拿到结果后收尾（第一条成功、第二条非零退出）。
      content = JSON.stringify({ type: 'say', text: 'shell 跑完了' });
    } else if (user.includes('虚拟机档 shell-only')) {
      // shell-only 的 VM 段：经 shell 工具调 solomni CLI 工具门，验证 guest 前缀与 guest shim 路径。
      let boundary = -1;
      for (let i = 0; i < msgs.length; i++) if (msgs[i].role === 'user') boundary = i;
      const ran = msgs.slice(boundary + 1).filter((m) => m.role === 'tool').length;
      if (ran === 0) {
        calls = [{
          id: 'call_vm_shell_only',
          type: 'function',
          function: {
            name: 'shell',
            arguments: JSON.stringify({
              command: "solomni tools --json > shell-only-catalog.json && cat shell-only-catalog.json && grep '^PRETTY_NAME=' /etc/os-release && printf 'SHIM-SHELL-ONLY-OK\\n'",
              timeout_secs: 60,
            }),
          },
        }];
      } else {
        content = JSON.stringify({ type: 'say', text: 'guest shell-only 跑完了' });
      }
    } else if (sawToolResult && user.includes('虚拟机档 shell')) {
      // VM 档第二次发言：先跑一条 guest shell，拿到结果后收尾。
      let boundary = -1;
      for (let i = 0; i < msgs.length; i++) if (msgs[i].role === 'user') boundary = i;
      const ran = msgs.slice(boundary + 1).filter((m) => m.role === 'tool').length;
      if (ran === 0) {
        calls = [{
          id: 'call_vm_shell',
          type: 'function',
          function: {
            name: 'shell',
            arguments: JSON.stringify({
              command: "printf 'VM-SHELL-OK\\n' > shell-guest.txt; printf 'VM-SHELL-OK\\n'",
              timeout_secs: 30,
            }),
          },
        }];
      } else {
        content = JSON.stringify({ type: 'say', text: 'guest shell 跑完了' });
      }
    } else if (user.includes('虚拟机档 POSIX')) {
      // VM 档 POSIX 语义：workspace 内 symlink、native 二进制执行、chmod +x 脚本、相对脚本 shebang 与 npm 的 env node。
      let boundary = -1;
      for (let i = 0; i < msgs.length; i++) if (msgs[i].role === 'user') boundary = i;
      const ran = msgs.slice(boundary + 1).filter((m) => m.role === 'tool').length;
      if (ran === 0) {
        const posix = [
          'set -e',
          'set -o pipefail',
          'if [ -n "$BASH_VERSION" ]; then echo BASH-OK; fi',
          'echo SHELL=$SHELL',
          'echo NPM-SHELL=$npm_config_script_shell',
          "printf 'VM-POSIX-OK\\n' > posix.txt",
          'ln -s posix.txt link.txt',
          'readlink link.txt',
          'cat link.txt',
          'cp /bin/true ./true-bin',
          './true-bin',
          'echo TRUE-RC=$?',
          "printf '#!/bin/sh\\necho SCRIPT-OK\\n' > run.sh",
          'chmod +x run.sh',
          './run.sh',
          "cat > shebang.js <<'EOF'",
          '#!/usr/bin/env node',
          "console.log('SHEBANG-OK')",
          'EOF',
          'chmod +x shebang.js',
          './shebang.js',
          'npm --version',
          'mkdir -p localpkg/bin',
          "cat > localpkg/package.json <<'EOF'",
          '{"name":"vm-local-tool","version":"1.0.0","bin":{"vm-local-tool":"bin/cli.js"}}',
          'EOF',
          "cat > package.json <<'EOF'",
          '{"name":"vm-posix-check","version":"1.0.0","private":true}',
          'EOF',
          "cat > localpkg/bin/cli.js <<'EOF'",
          '#!/usr/bin/env node',
          "console.log('NPM-BIN-OK')",
          'EOF',
          'chmod +x localpkg/bin/cli.js',
          'npm install --offline --no-audit --no-fund --loglevel=error ./localpkg',
          'readlink node_modules/.bin/vm-local-tool',
          './node_modules/.bin/vm-local-tool',
          'echo HOME=$HOME',
          'echo TMPDIR=$TMPDIR',
          'stat -f -c "FS=%t %T" "$HOME"',
          "printf 'LOCAL-OK\\n' > \"$HOME/home-probe.txt\"",
          'cat "$HOME/home-probe.txt"',
          'for t in gdb pkg-config cmake ninja autoconf automake patch zip unzip git; do command -v $t >/dev/null || exit 1; done',
          'echo DEV-TOOLS-OK',
          'tsc --version',
          'cmake --version | head -1',
          'make --version | head -1',
          'gcc --version | head -1',
          'echo POSIX-ALL-OK',
        ].join('\n');
        calls = [{
          id: 'call_vm_posix',
          type: 'function',
          function: { name: 'shell', arguments: JSON.stringify({ command: posix, timeout_secs: 300 }) },
        }];
      } else {
        content = JSON.stringify({ type: 'say', text: 'POSIX 语义验完了' });
      }
    } else if (user.includes('虚拟机档端点')) {
      // VM 档第三次发言：在 guest 里跑独立 solomni work（经宿主受控端点）。
      let boundary = -1;
      for (let i = 0; i < msgs.length; i++) if (msgs[i].role === 'user') boundary = i;
      const ran = msgs.slice(boundary + 1).filter((m) => m.role === 'tool').length;
      if (ran === 0) {
        calls = [{
          id: 'call_vm_endpoint',
          type: 'function',
          function: {
            name: 'shell',
            arguments: JSON.stringify({ command: 'solomni work status --json', timeout_secs: 30 }),
          },
        }];
      } else {
        content = JSON.stringify({ type: 'say', text: 'guest 端点验完了' });
      }
    } else if (sawToolResult && allUser.includes('绝对路径读一下')) {
      // pull 完的第二轮：外部工具读**沙箱里**的那一份（共享区对工具进程不可达）。
      // 按工具结果条数收尾，别拿"成功输出里有没有内容"当判据——失败时会无限重发同一个调用。
      const nAbs = (allUser.match(/\[工具结果\]/g) || []).length;
      content = nAbs <= 1
        ? JSON.stringify({ type: 'tool', module: 'toolbox', name: 'read_txt', args: { path: (sandboxRoot || '') + '/g.txt' } })
        : JSON.stringify({ type: 'say', text: '读过了。' });
    } else if (sys.includes('【工作环境】') && !sawToolResult) {
      if (user.includes('跑 shell')) {
        // 零模块 agent 的 shell：一条成功（写私有沙箱 + 中文），一条非零退出；平台语法分开。
        const win = sys.includes('Windows 宿主');
        const ok = win
          ? "$dir = (Get-Location).Path; Write-Output ('PWD=' + $dir); [System.IO.File]::WriteAllText((Join-Path $dir 'shell-ok.txt'), 'SHELL-OK-中文'); Write-Output 'SHELL-OK-中文'"
          : "printf 'PWD=%s\\n' \"$PWD\"; printf 'SHELL-OK-中文\\n' > shell-ok.txt; printf 'SHELL-OK-中文\\n'";
        content = JSON.stringify({
          type: 'tool',
          calls: [
            { name: 'shell', args: { command: ok, timeout_secs: 30 } },
            { name: 'shell', args: { command: 'exit 7', timeout_secs: 30 } },
          ],
        });
      } else if (/read_txt/.test(sys)) {
        // 该 agent 的某个模块声明了外部工具（夹具 toolbox）：用**相对路径**调用，专门验证 cwd = 它自己的模块目录。
        const env = { type: 'tool', module: 'toolbox', name: 'read_txt', args: { path: 'e2e.txt' } };
        if (user.includes('不要写模块')) {
          delete env.module; // 故意漏 module：验证核心如实报错而不猜
          content = JSON.stringify(env);
        } else if (user.includes('半截信封')) {
          content = '好的。{"type":"tool","name":"shell","args":{"path":"a"}';
        } else if (user.includes('坏信封')) {
          // 合法工具名（shell）+ 坏括号：信封本身不合法，不该退化成「未知工具」或被执行。
          // 在完整对象的最外层右括号前插一个 ]，与旧 write 形同：括号扫描平衡但 JSON 非法。
          const bad = JSON.stringify({
            type: 'tool',
            name: 'shell',
            args: { command: 'printf BAD-ENVELOPE-RAN > bad-envelope-ran.txt', timeout_secs: 30 },
          });
          content = bad.slice(0, -1) + ']}';
        } else if (user.includes('绝对路径')) {
          // 当前模型：共享区对 agent 只读，外部工具要先经 work_add 检出进沙箱再读。
          // 注意：本块上面有一个局部变量也叫 env（read_txt 的信封），这里不能调那个辅助函数。
          content = JSON.stringify({ type: 'tool', name: 'work_add', args: { paths: ['g.txt'] } });
        } else if (user.includes('虚拟机档')) {
          // 虚拟机档验收：读 guest 的 /etc/os-release，证明工具真在 guest 里跑（宿主不是 Debian）。
          // standard 的声明面只有核心与元工具，模块工具要经 tool_call 网关传 canonical id。
          calls = [{ id: 'call_vm', type: 'function', function: { name: 'tool_call', arguments: JSON.stringify({ id: 'toolbox.read_txt', args: { path: '/etc/os-release' } }) } }];
        } else if (user.includes('顺便')) {
          content = '我先看一下这个文件。' + JSON.stringify(env);
        } else {
          content = JSON.stringify(env);
        }
      } else {
        // 单 agent（模块无外部工具）：文件改动经 shell 调 solomni filetools（不带 --expect 只新建）。
        // 提示词里没有文件工具名时（上传/@ 引用的旅程）只回一句文本，不额外造工具调用。
        if (user.includes('记一笔')) {
          content = env('shell', {
            command: "solomni filetools write mock-note.txt --content '来自 filetools' --json",
            timeout_secs: 30,
          });
        } else {
          content = JSON.stringify({ type: 'say', text: '收到' });
        }
      }
    } else {
      content = JSON.stringify({ type: 'say', text: '收到' });
    }
    // 记下这一轮请求的**消息形状**（驱动要断言协议形状真的发出去了）。
    lastSeen = {
      assistantWithCalls: msgs.filter((m) => m.role === 'assistant' && Array.isArray(m.tool_calls) && m.tool_calls.length > 0).length,
      toolMsgs: msgs.filter((m) => m.role === 'tool').length,
      toolIds: msgs.filter((m) => m.role === 'tool').map((m) => m.tool_call_id),
    };
    if (j.stream) {
      res.setHeader('Content-Type', 'text/event-stream');
      if (calls) {
        // 分片按 index 来（与真实供应商同形）：name/id 在第一片，arguments 一片给全。
        calls.forEach((c, i) => {
          res.write('data: ' + JSON.stringify({
            choices: [{ delta: { tool_calls: [{ index: i, id: c.id, type: 'function', function: { name: c.function.name, arguments: c.function.arguments } }] } }],
          }) + '\n\n');
        });
        res.write('data: ' + JSON.stringify({ choices: [{ delta: {}, finish_reason: 'tool_calls' }] }) + '\n\n');
      } else {
        res.write('data: ' + JSON.stringify({ choices: [{ delta: { content } }] }) + '\n\n');
      }
      res.write('data: [DONE]\n\n');
      res.end();
      return;
    }
    res.setHeader('Content-Type', 'application/json');
    if (calls) {
      res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: '', tool_calls: calls }, finish_reason: 'tool_calls' }] }));
      return;
    }
    res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content } }] }));
  });
}).listen(PORT, '127.0.0.1', () => console.log('MOCK-UP ' + PORT));
