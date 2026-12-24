import json, os, sys, time, uuid
here = os.path.dirname(os.path.abspath(__file__))
raw = sys.argv[1:]
want_json = False
want_help = False
if raw and raw[0] in ('tools', '--tools'):
    rest = raw[1:]; query = ''; i = 0
    while i < len(rest):
        if rest[i] == '--json':
            i += 1
        elif rest[i] == '--query':
            query = rest[i + 1] if i + 1 < len(rest) else ''; i += 2
        else:
            query = rest[i]; i += 1
    req = {'tool': '__tools__', 'args': {'query': query}, 'json': True}
else:
    if raw and raw[0] == 'tool': raw = raw[1:]
    if not raw:
        print('用法：solomni tools --json [查询词] | solomni tool <tool-id> [--help] [--参数 值] [--args-json JSON] [--json]', file=sys.stderr); sys.exit(2)
    tool = raw[0]; rest = raw[1:]; args = {}; i = 0; want_help = False
    while i < len(rest):
        w = rest[i]
        if w == '--help': want_help = True; i += 1; continue
        if w == '--args-json': args = json.loads(rest[i + 1]); i += 2; continue
        if w == '--args-file':
            with open(rest[i + 1], encoding='utf-8-sig') as f: args = json.load(f)
            i += 2; continue
        if w == '--stdin': args = json.load(sys.stdin); i += 1; continue
        if w == '--json': want_json = True; i += 1; continue
        if w.startswith('--'):
            key = w[2:]
            if '=' in key: key, value = key.split('=', 1)
            elif i + 1 >= len(rest) or rest[i + 1].startswith('--'): value = True
            else: value = rest[i + 1]; i += 1
            if isinstance(value, str):
                if value.lower() in ('true', 'false'): value = value.lower() == 'true'
                else:
                    try: value = int(value)
                    except ValueError:
                        try: value = float(value)
                        except ValueError: pass
            args[key] = value; i += 1; continue
        print('多余的位置词：' + w, file=sys.stderr); sys.exit(2)
    if want_help:
        req = {'tool': '__help__', 'args': {'id': tool}, 'json': want_json}
    else:
        req = {'tool': tool, 'args': args, 'json': want_json}
rid = uuid.uuid4().hex
req_path = os.path.join(here, 'req-' + rid + '.json')
resp_path = os.path.join(here, 'resp-' + rid + '.json')
tmp = req_path + '.tmp'
with open(tmp, 'w', encoding='utf-8') as f: json.dump(req, f, ensure_ascii=False)
os.replace(tmp, req_path)
deadline = time.time() + 120
while time.time() < deadline:
    if os.path.exists(resp_path):
        with open(resp_path, encoding='utf-8') as f: resp = json.load(f)
        os.remove(resp_path)
        out = resp.get('output', '')
        if want_json and not want_help:
            print(json.dumps(resp, ensure_ascii=False))
        else:
            sys.stdout.write(out)
            if out and not out.endswith('\n'):
                sys.stdout.write('\n')
        sys.exit(int(resp.get('exit', 0)))
    time.sleep(0.02)
print('工具调用超时（核心没有回应）', file=sys.stderr); sys.exit(5)