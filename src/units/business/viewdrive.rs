//! 目的：`viewdrive`（视图盘单元）——把产品根映射成盘符，容器 cwd 走视图写法，产品根之外不必再授祖先链。
//! 管：盘符分配与回收、记录文件的多实例复用与清扫、字母预留、路径编解码（PathCodec），以及给围栏的当前视图值。
//! 不管：ACL 怎么授（围栏机制）、容器怎么起（围栏 / 容器机制）、界面怎么显示（呈现层）。
//! 联动：入口与守门进程经本单元 api 取；内核只经 `kernel::contracts::view` 读当前视图值。

pub mod api;
pub mod detail;
pub mod domain;
