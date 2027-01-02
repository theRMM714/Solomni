/* 目的：外壳横幅文案（工具链缺失与回退）。 */
export const shellCopy = {
  fenceTitle: '本机围栏不可用',
  fenceAction: '去设置',
  toolchainTitle: '基础工具链未安装',
  updateTitle: '发现可用更新',
  domainErrorTitle: '登记处 / 模块配置错误',
  domainErrorAction: '重新读取',
  updateAction: '安装与更新',
  missingPrefix: '基础工具链未安装：',
  provision: '补全：node start.js --provision --ensure=toolchain --yes',
  fenced: '宿主回退在围栏下不可授权（',
  fencedTail: '）；工具调用会问是否本次无围栏跑。',
  absent: '宿主 PATH 也没有：',
  loadingTip: '正在加载工作区…',
  loadErrorTitle: '主区加载失败',
  loadErrorFallback: '暂时无法读取页面状态',
  retry: '重试',
};
