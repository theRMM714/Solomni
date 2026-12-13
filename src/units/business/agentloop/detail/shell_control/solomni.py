import json, os, sys, time, uuid
here = os.path.dirname(os.path.abspath(__file__))
raw = sys.argv[1:]
want_json = False
if raw and raw[0] in ('tools', '--tools'):
    req = {'tool': '__tools__', 'args': {}, 'json': True}
else:
    if raw and raw[0] == 'tool': raw = raw[1:]
    if not raw:
        print('用法：solomni tool <tool-id> [--参数 值] [--args-json JSON] [--json]', file=sys.stderr); sys.exit(2)
    tool = raw[0]; rest = raw[1:]; args = {}; i = 0
    while i < len(rest):
        w = rest[i]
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
        if want_json: print(json.dumps(resp, ensure_ascii=False))
        else: sys.stdout.write(resp.get('output', ''))
        sys.exit(int(resp.get('exit', 0)))
    time.sleep(0.02)
print('工具调用超时（核心没有回应）', file=sys.stderr); sys.exit(5)