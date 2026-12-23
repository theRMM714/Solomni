/* 目的：请求记录的文案。视图只决定摆在哪一层，事实与说明都在这里。
 * 不管：记录读取与渲染（见同目录 prompt-history.js）。 */

export const promptHistoryCopy = {
  title: '发给供应商的请求',
  reading: '正在读取…',
  readingSeq: (seq) => '正在读取 #' + seq + '…',
  empty: '还没有记录。发生一次模型调用后就会出现在这里。',
  closed: '当前已关闭记录（设置里可开）。',
  failure: (msg) => '读取失败：' + msg,
  back: '← 返回列表',
  truncatedFlag: '已截断',
  truncatedWarn: '这条记录超过单条上限，正文与参数已按 UTF-8 边界截断。',
  detail: '由后端给出的有序请求结构：顶层工具声明（请求的独立 tools 字段，不属于 messages）在最前，随后是按实际 messages[] 顺序的每条消息。会话对话与当前回合的工具循环（用户 / 助手 / 工具结果 / note / 压缩摘要）折成一条 {{session_history}}，不保存这段正文；一次性任务的整段输入按实际消息显示。块的种类与先后以后端 parts 为准，前端只按数组序展示。',
  sourceCore: '核心编排（内部）',
  sourceMember: '成员会话',
  sourceUnknown: '未知',
  noModel: '（未记录模型）',
  noModelShort: '（未记录）',
  labels: {
    seq: '请求序号',
    time: '时间',
    source: '来源',
    model: '模型',
    messages: '消息数',
    tools: '工具声明',
  },
  toolsHead: (n) => '工具声明（' + n + ' 条，请求的独立字段）',
  unknownPart: (kind) => '未识别的请求块 · ' + (kind || '?'),
  unknownPartSummary: '原始 JSON',
  listLead: (limit) => '保留最近 ' + limit + ' 条实际发给供应商的请求；点一条看完整结构。',
};
