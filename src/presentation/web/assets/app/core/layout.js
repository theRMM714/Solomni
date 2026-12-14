/* 目的：视图尺寸的持久化（侧栏宽 / 输入区高 / 终端高），localStorage 一份布局键。
 * 管：读/写布局尺寸（夹取由调用方 splitter 做）；存不了只留内存态。
 * 不管：拖拽交互（ui/splitter）、具体应用（各功能）。
 * 联动：sidebar/composer/terminal 取它读写各自尺寸；与侧栏 rail 键同套路。 */

const KEY = 'solomni.ui.layout';
const DEFAULTS = { sidebarW: 264, composerH: 0, terminalH: 300 };
let cache = null;

function load(g) {
  if (cache) return cache;
  try { cache = Object.assign({}, DEFAULTS, JSON.parse(g.localStorage.getItem(KEY) || '{}')); }
  catch (e) { cache = Object.assign({}, DEFAULTS); }
  return cache;
}

export function getLayout(g, key) { return load(g)[key]; }
export function setLayout(g, key, value) {
  const l = load(g);
  l[key] = value;
  try { g.localStorage.setItem(KEY, JSON.stringify(l)); } catch (e) { /* 存不了只留内存态 */ }
}
export function layoutDefaults() { return Object.assign({}, DEFAULTS); }
