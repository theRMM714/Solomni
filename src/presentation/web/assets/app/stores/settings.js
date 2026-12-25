/* 目的：设置项与枚举的只读投影——思考档位、网络档位都来自 /api/state 的 settings。
 * 管：DEFAULT_THINKING_LEVELS / thinkingLevels / thinkingLabel / PERMISSION_ORDER / PERMISSION_LABELS / hasNetworkTier。
 * 不管：不读写其它状态、不发请求、不碰 DOM。
 * 联动：状态栏与设置中心按这里的档位渲染，兜底值只在本文件出现一次。 */

let state;

/* 思考强度的兜底目录：后端 /api/state 的 settings.thinking 是权威；桩或加载失败时仍能画出四档。 */
export const DEFAULT_THINKING_LEVELS = [
  { id: 'off' },
  { id: 'low' },
  { id: 'high' },
  { id: 'max' },
];

export function thinkingLevels() {
  const t = state.settings && state.settings.thinking;
  const levels = t && Array.isArray(t.levels) ? t.levels : [];
  return levels.length ? levels : DEFAULT_THINKING_LEVELS;
}

export function thinkingLabel(id) {
  return String(id || '');
}


export const PERMISSION_ORDER = ['offline', 'online'];

export const PERMISSION_LABELS = {
  offline: '离线',
  online: '联网',
};

/** 目的：这份策略声明有没有网络档位能力（能断网或能放行公网）；没声明就不渲染网络档位控件。 */
export function hasNetworkTier(capabilities) {
  return Array.isArray(capabilities)
    && (capabilities.includes('net_off') || capabilities.includes('net_public'));
}


/// 挂载：装配依赖并把本模块的入口交给组装点。
export function mount(root, deps) {
  ({ state } = deps);
  Object.assign(root, { DEFAULT_THINKING_LEVELS, thinkingLevels, thinkingLabel, PERMISSION_ORDER, PERMISSION_LABELS });
}
