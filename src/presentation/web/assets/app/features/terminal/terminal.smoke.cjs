/* terminal 冒烟：FitAddon UMD 形态解析（命名空间对象 / 直接类），防「xterm.js 未加载」误判回归。 */
const { fitCtor } = require('./terminal.js');
const fails = [];
class FakeFit {}
// 命名空间形态（真实 addon-fit UMD）：{FitAddon: class}
if (fitCtor({ FitAddon: { FitAddon: FakeFit } }) !== FakeFit) fails.push('命名空间形态没解析出类');
// 直接类形态
if (fitCtor({ FitAddon: FakeFit }) !== FakeFit) fails.push('直接类形态没解析出类');
// 未加载
if (fitCtor({}) != null) fails.push('未加载应给 null/undefined');
if (fails.length) { console.error('TERMINAL-SMOKE-FAIL', fails); process.exit(1); }
console.log('TERMINAL-SMOKE-OK');
