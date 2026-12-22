/* 目的：转录滚动的跟随与内容高度判定——纯函数，只吃尺寸数字，不碰 DOM。
 * 管：距底距离、双滚动跟随锁存该不该翻开（外层与最新回合内层都在底才跟随）、
 *   流式内容高度（含最新回合内层 scrollHeight）与按回合 key 取回内层滚动位置。
 * 不管：写 scrollTop、建浮标节点（./stream.js）、排队渲染节拍（同文件 scheduleLiveTick）。
 * 联动：stream.js 在 #stream 的 scroll capture 委托里调用本模块推进锁存，渲染路径不再重判。 */

/// 距底容差：只认"真的在底部"。留几像素给分数坐标（缩放 / 高 DPI），
/// 但必须远小于用户一次轻微上滚的距离，否则就会把"用户想往回看"当成"还在底部"。
export const FOLLOW_EDGE = 12;

/// 距底还剩多少像素；滚动越界（内容比视口短、回弹）一律按 0 算。
export function bottomGap(box) {
  const gap = box.scrollHeight - box.scrollTop - box.clientHeight;
  return gap > 0 ? gap : 0;
}

/// 一次滚动之后的跟随状态：外层在底，并且（若有）最新回合内层也在底，才算跟随。
/// 只在 scroll 事件里调用——渲染路径每帧重判会把容差以内的上滚立刻吃掉。
export function followAfterScroll(box, inner) {
  if (bottomGap(box) > FOLLOW_EDGE) return false;
  return !inner || bottomGap(inner) <= FOLLOW_EDGE;
}

/// 流式内容高度：外层内容高度 + 最新回合内层内容高度。
/// 内层被 max-height 限高后，它的增长不改变外层 scrollHeight；只量外层会判不出「新消息」。
export function contentHeight(outer, inner) {
  const oh = outer && typeof outer.scrollHeight === 'number' ? outer.scrollHeight : 0;
  const ih = inner && typeof inner.scrollHeight === 'number' ? inner.scrollHeight : 0;
  return oh + ih;
}

/// 整帧重建后恢复某回合内层位置：只认同会话重建前按回合 key 记下的非负数字；没有记录返回 null。
export function scrollTopFrom(saved, key) {
  const v = saved && typeof saved.get === 'function' ? saved.get(key) : undefined;
  return typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : null;
}
