/* 目的：agent 功能的长文案（MCP 连接待确认汇总与选择器提示）。
 * 管：第一层标题与说明；具体声明与状态查 /api/state 的 mcp_connections。
 * 不管：交互与提交（见同目录 agents.js）。 */

export const agentsCopy = {
  connPendingTitle: '{n} 个 MCP 连接工具定义待确认',
  connPendingText: '未确认前模型看不到这些连接的工具；请显式确认工具定义。确认后需新建 / 重建会话才能使用。',
  connPendingTextNoCtx: '未确认前模型看不到这些连接的工具；请显式确认工具定义。请到 设置 → MCP 连接 逐个确认。确认后需新建 / 重建会话才能使用。',
  connPendingTextMany: '未确认前模型看不到这些连接的工具；请显式确认工具定义。（超过 3 个，可到 设置 → MCP 连接 逐个确认）确认后需新建 / 重建会话才能使用。',
  cardWarn: '{n} 个 MCP 连接工具定义待确认，模型看不到其工具；请到 设置 → MCP 连接 确认后新建 / 重建会话。',
  pickerPendingTitle: '有 {n} 个 MCP 连接工具定义待确认',
  pickerPendingText: '未确认前模型看不到这些连接的工具；可在下方点「确认」显式确认，或到 设置 → MCP 连接 逐个确认；确认后需新建 / 重建会话才能使用。',
};
