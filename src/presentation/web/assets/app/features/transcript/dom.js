/* 目的：转录流式容器的归属状态——定稿容器、流式容器、打字指示、流式渲染节拍、已渲染计数，
 *   以及回合（一次触发到收尾）的列表与跟随锁存。
 * 管：唯一的可变持有者（boxes）：谁创建、重置、切换会话都改这里；跨模块共享只此一处。
 * 不管：不创建节点、不渲染、不吸收事件；建节点在 ./turn.js 与 ./stream.js。
 * 联动：turn.js（整帧重建、只追加、回合容器）与 stream.js（流式增量、回合内滚动）读写同一份状态，
 *   避免两模块互相 import。 */

/// 容器当前属于哪个会话、已渲染到第几轮、已渲染出哪些回合、流式块与打字指示挂在哪、
/// 合并渲染节拍是否已排。
export const boxes = {
  owner: null,
  done: null,
  live: null,
  typing: null,
  tickScheduled: false,
  /// 本帧已建出的回合句柄（按出现顺序；最后一个就是"最新回合"）。
  loops: [],
  /// 回合键 → 该回合体是否跟随底部。用户在哪一轮滚开，就只钉住另外几轮。
  follows: new Map(),
  /// 回合体的滚动归 stream.js 处理：turn.js 建节点时把事件转过来（避免反向 import）。
  onLoopScroll: null,
  /// 每回合的「回到底部」浮标也由 stream.js 造（它管滚动），turn.js 建回合时取用。
  makeJump: null,
  doneState: { owner: null, count: 0, show: null, note: '', last: null, loop: null },
};
