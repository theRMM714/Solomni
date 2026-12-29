/* terminal 冒烟：FitAddon UMD 形态解析、xterm 按需加载与去重、首屏不预载 xterm。 */
const fs = require('fs');
const path = require('path');
const { fitCtor, loadXterm } = require('./terminal.js');
const fails = [];
class FakeFit {}
// 命名空间形态（真实 addon-fit UMD）：{FitAddon: class}
if (fitCtor({ FitAddon: { FitAddon: FakeFit } }) !== FakeFit) fails.push('命名空间形态没解析出类');
// 直接类形态
if (fitCtor({ FitAddon: FakeFit }) !== FakeFit) fails.push('直接类形态没解析出类');
// 未加载
if (fitCtor({}) != null) fails.push('未加载应给 null/undefined');

const html = fs.readFileSync(path.join(__dirname, '..', '..', '..', 'index.html'), 'utf8');
if (/vendor\/xterm\//.test(html)) fails.push('index.html 不应在首屏加载 xterm 资源');

function makeEnv() {
  const nodes = [];
  const win = {};
  const doc = {
    head: {
      appendChild(n) {
        nodes.push(n);
        setTimeout(() => {
          if (n.tagName === 'script' && n.attrs.src.endsWith('/xterm.js')) win.Terminal = function Terminal() {};
          if (n.tagName === 'script' && n.attrs.src.endsWith('/addon-fit.js')) win.FitAddon = { FitAddon: FakeFit };
          if (typeof n.onload === 'function') n.onload();
        }, 0);
      },
    },
    querySelector(sel) {
      return sel === 'link[data-xterm-css]' ? (nodes.find((n) => n.tagName === 'link') || null) : null;
    },
    createElement(tag) {
      return { tagName: tag, attrs: {}, setAttribute(k, v) { this.attrs[k] = String(v); } };
    },
  };
  return { doc, win, nodes };
}

(async () => {
  const env = makeEnv();
  await Promise.all([loadXterm(env.doc, env.win), loadXterm(env.doc, env.win)]);
  const urls = env.nodes.map((n) => n.attrs.src || n.attrs.href);
  if (urls.length !== 3 || urls[0] !== '/assets/vendor/xterm/xterm.css' || urls[1] !== '/assets/vendor/xterm/xterm.js' || urls[2] !== '/assets/vendor/xterm/addon-fit.js') {
    fails.push('xterm 应按需注入 CSS 与脚本且只加载一次：' + JSON.stringify(urls));
  }
  const ready = makeEnv();
  ready.win.Terminal = function Terminal() {};
  ready.win.FitAddon = FakeFit;
  await loadXterm(ready.doc, ready.win);
  if (ready.nodes.length) fails.push('xterm 已就绪时不应重复加载');
  if (fails.length) { console.error('TERMINAL-SMOKE-FAIL', fails); process.exit(1); }
  console.log('TERMINAL-SMOKE-OK');
})();
