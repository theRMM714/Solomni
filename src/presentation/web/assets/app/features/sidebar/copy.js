/* 目的：会话历史的说明文案。 */
export const sidebarCopy = {
  sandboxUnavailable: {
    title: '这条会话的执行环境当前不可用',
    kept: '本次仍会打开（历史记录不受影响），但在补齐之前，这条会话要起进程的执行会被拒绝。',
    enable: '要真正用上它：在会话配置里点「补齐依赖…」把缺的装进项目内；不需要就在「编辑」里换一个执行环境。',
  },
  damaged: {
    mark: '记录损坏',
    group: (n) => '记录损坏（' + n + '）',
    tip: (name, error, path) => name + '\n记录损坏：' + error + '\n' + path,
    noticeTitle: '会话记录损坏',
    notice: (name, error, path) =>
      '会话「' + name + '」的记录无法解析，已从会话树收起。\n错误：' + error + '\n记录路径（相对历史根）：' + path,
  },
  wsTreesUnloaded: (trees, damaged) => damaged > 0
    ? '有 ' + trees + ' 棵会话树但记录未载入：查看下方「记录损坏（' + damaged + '）」'
    : '有 ' + trees + ' 棵会话树，记录待载入',
};
