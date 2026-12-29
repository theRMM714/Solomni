/* 顶栏结构冒烟：会话标签必须与品牌、连接状态同在顶栏，不再单独占一行。
 * 用法：node src/presentation/web/assets/layout.smoke.cjs （输出 LAYOUT-SMOKE-OK / FAIL）
 */
const fs = require('fs');
const path = require('path');
const html = fs.readFileSync(path.join(__dirname, 'index.html'), 'utf8');
const header = (html.match(/<header class="topbar">[\s\S]*?<\/header>/) || [])[0] || '';
const main = (html.match(/<main class="main">[\s\S]*?<\/main>/) || [])[0] || '';
const failures = [];
const tabsAt = header.indexOf('<nav id="tabs"');
const connAt = header.indexOf('id="conn-state"');
if (!header) failures.push('找不到 <header class="topbar">');
if (tabsAt < 0) failures.push('顶栏里没有 #tabs');
if (connAt < 0) failures.push('顶栏里没有连接状态');
if (tabsAt >= 0 && connAt >= 0 && tabsAt > connAt) failures.push('#tabs 应在连接状态之前');
if (main.indexOf('id="tabs"') >= 0) failures.push('主区里仍有独立的 #tabs 行');
if (failures.length) { console.error('LAYOUT-SMOKE-FAIL', failures); process.exit(1); }
console.log('LAYOUT-SMOKE-OK');
