import json, os, sys, time, uuid

here = os.path.dirname(os.path.abspath(__file__))
req = {'argv': sys.argv[1:]}
rid = uuid.uuid4().hex
req_path = os.path.join(here, 'req-' + rid + '.json')
resp_path = os.path.join(here, 'resp-' + rid + '.json')
tmp = req_path + '.tmp'
with open(tmp, 'w', encoding='utf-8') as f:
    json.dump(req, f, ensure_ascii=False)
os.replace(tmp, req_path)
deadline = time.time() + 120
while time.time() < deadline:
    if os.path.exists(resp_path):
        with open(resp_path, encoding='utf-8') as f:
            resp = json.load(f)
        os.remove(resp_path)
        out = resp.get('output', '')
        sys.stdout.write(out)
        if out and not out.endswith('\n'):
            sys.stdout.write('\n')
        sys.exit(int(resp.get('exit', 0)))
    time.sleep(0.02)
print('工具调用超时（核心没有回应）', file=sys.stderr)
sys.exit(5)
