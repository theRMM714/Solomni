/* 主布局结构冒烟：当前左右两栏；品牌在左栏，横幅在中间顶栏之上，标签在中间顶栏内。
 * 用法：node src/presentation/web/assets/layout.smoke.cjs （输出 LAYOUT-SMOKE-OK / FAIL）
 */
const fs = require('fs');
const path = require('path');
const html = fs.readFileSync(path.join(__dirname, 'index.html'), 'utf8');
const css = fs.readFileSync(path.join(__dirname, 'style.css'), 'utf8');
const failures = [];
const at = (needle, from = 0) => html.indexOf(needle, from);
const layoutAt = at('<div class="layout">');
const sidebarAt = at('<aside id="sidebar"');
const sidebarEnd = at('</aside>', sidebarAt);
const centerAt = at('<div class="center-column">');
const topbarAt = at('<header class="center-topbar">');
const topbarEnd = at('</header>', topbarAt);
const mainAt = at('<main class="main">');
const brandAt = at('<div class="brand">');
if (layoutAt < 0 || sidebarAt < 0 || centerAt < 0) failures.push('缺左栏或主区结构');
if (topbarAt < 0) failures.push('找不到中间顶栏 .center-topbar');
if (brandAt < 0 || brandAt < sidebarAt || brandAt > sidebarEnd) failures.push('品牌不在左栏内');
if (at('id="btn-sidebar-collapse"') < sidebarAt || at('id="btn-sidebar-collapse"') > sidebarEnd) failures.push('桌面收起侧栏按钮不在左栏品牌头内');
if (centerAt >= 0 && brandAt > centerAt) failures.push('品牌跑到了中间栏');
if (topbarAt >= 0 && topbarAt > centerAt && html.indexOf('id="tabs"') < topbarAt) failures.push('标签在中间顶栏之前');
if (topbarEnd < 0 || at('id="tabs"') < topbarAt || at('id="tabs"') > topbarEnd) failures.push('#tabs 不在中间顶栏内');
const bans = ['fence-banner', 'toolchain-banner', 'update-banner'];
for (const id of bans) {
  const p = at('id="' + id + '"');
  if (p < 0) failures.push('缺横幅 ' + id);
  else if (p < centerAt || p > topbarAt) failures.push('横幅 ' + id + ' 不在中间顶栏之上');
}
if (at('id="btn-drawer"') < topbarAt || at('id="btn-drawer"') > topbarEnd) failures.push('移动抽屉按钮不在中间顶栏内');
if (at('id="conn-state"') < topbarAt || at('id="conn-state"') > topbarEnd) failures.push('连接状态不在中间顶栏内');
if (mainAt < 0 || mainAt < topbarEnd) failures.push('主区不在中间顶栏之后');
if (/<header class="topbar">/.test(html)) failures.push('仍有横跨全宽的旧顶栏');
/* 子会话行必须在顶栏的标签区里纵向续排，不能挤掉顶栏或排成同一行。 */
const tabsRule = (css.match(/\.tabs\s*\{[^}]*\}/) || [''])[0];
if (!/flex-direction:\s*column/.test(tabsRule)) failures.push('.tabs 不再是逐层纵排');
if (!/\.tab-row\.sub\s*\{[^}]*padding-left/.test(css)) failures.push('缺子会话行的缩进规则');
/* 侧栏拖拽边界默认不画线：视觉宽度 0、只留命中带；鼠标进入只变光标，键盘聚焦才有焦点底。 */
const splitterRule = (css.match(/\.splitter-v\s*\{[^}]*\}/) || [''])[0];
if (!/width:\s*0/.test(splitterRule)) failures.push('侧栏竖向分隔条仍占可见宽度');
if (/\.splitter:hover/.test(css)) failures.push('分隔条 hover 仍绘制可见线');
if (!/#sidebar-splitter:focus-visible::before/.test(css)) failures.push('侧栏分隔条缺键盘焦点提示');
if (failures.length) { console.error('LAYOUT-SMOKE-FAIL', failures); process.exit(1); }
console.log('LAYOUT-SMOKE-OK');
