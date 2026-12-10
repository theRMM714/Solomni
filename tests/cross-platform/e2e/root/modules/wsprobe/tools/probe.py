#!/usr/bin/env python3
"""e2e 夹具工具：按参数读一个路径，或（给了 content 时）往它写。

参数经 stdin JSON 传入：{"path": "...", "content": "..."(可选)}。
失败一律是非零退出 + stderr 带上 errno：围栏拒绝（EACCES）与路径/挂载不在场（ENOENT）要能在回执里分开，
旅程据此判「共享主副本不进按次允许集」而不是「外部根没挂进 guest」。
"""
import errno
import json
import sys


def fail(code, msg):
    sys.stderr.write(msg + "\n")
    sys.exit(code)


def main():
    try:
        args = json.loads(sys.stdin.read() or "{}")
    except ValueError as exc:
        fail(2, "参数不是合法 JSON：" + str(exc))
    path = str(args.get("path") or "")
    if not path:
        fail(2, "缺少参数：path")
    content = args.get("content")
    try:
        if content is None:
            with open(path, "r", encoding="utf-8", errors="replace") as f:
                sys.stdout.write(f.read())
            return
        with open(path, "w", encoding="utf-8") as f:
            f.write(content)
        sys.stdout.write("WROTE " + path + "\n")
    except OSError as exc:
        code = errno.errorcode.get(exc.errno, "?")
        fail(1, "%s: %s（errno=%s %s）" % (path, exc.strerror, exc.errno, code))


if __name__ == "__main__":
    try:
        sys.stdout.reconfigure(encoding="utf-8")
    except Exception:
        pass
    main()
