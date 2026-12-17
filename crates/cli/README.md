# solomni-cli

> 目的：Solomni 的业务无关 CLI 内核：命令声明、固定注册表与独立入口。
> 管：`StandaloneEntry` / `StandaloneBook`。
> 不管：任何业务语义；业务入口由注册它的单元实现。

## 模型

- 一个 `StandaloneEntry` 是一条不取产品根、不装配 core 就能分派的入口：一级词 + 一句话 + 自己的帮助与分派。
- 一个 `StandaloneBook` 是启动时由组合根建好的固定注册表；之后只读。顶层帮助、入口分派与后续命令目录都读同一份注册表。
- 注册表不依赖 `solomni` 的任何业务单元，也不拿 `Faces` / `Handle`。业务适配器实现入口并登记，方向是业务 → 本 crate。
