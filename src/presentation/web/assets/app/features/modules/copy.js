/* 目的：模块与服务页的长说明文案（纯数据，不含逻辑）。
 * 管：操作定义弹层里的说明文字（首层短、详情长；安全 / 不可逆提示不折叠）。
 * 不管：弹层渲染与动作（见同目录 modules.js）。
 * 联动：由 modules.js 引用；文案分层冒烟见 copy.smoke.cjs。 */

export const modulesCopy = {
  serviceDefinitionNote: {
    detail: '说明：已建立会话保留创建时的操作说明快照；批准只改变可用性，新说明在新建或重建会话后生效。未批准的定义不进入模型提示词或回执。',
  },
};
