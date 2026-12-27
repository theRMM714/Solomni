#!/usr/bin/env node
// 目的：合并三个发布 workflow 写进 guest-tools-channel/stable.json 的部件（基础 guest、guest-tools、solomni-mini）。
// 约束：只改 --kind 指明的一段；generation 取「旧值 + 1」与当前 Unix 秒的较大者，保持单调。
// 用法：node guest-channel.js merge --in <旧 stable.json，可缺> --out <新 stable.json> --kind <guest-tools|guest-image|solomni-mini> --key <映射键> --entry <entry.json>
'use strict';
const fs = require('fs');

const SECTIONS = { 'guest-tools': 'targets', 'guest-image': 'guests', 'solomni-mini': 'solomni_mini' };
const isHex64 = (s) => typeof s === 'string' && /^[0-9a-f]{64}$/i.test(s);
const safeVersion = (s) => typeof s === 'string' && s.length > 0 && s.length <= 80 && /^[A-Za-z0-9._-]+$/.test(s);

function validEntry(kind, e) {
  if (!e || typeof e !== 'object' || Array.isArray(e)) return 'entry 不是对象';
  for (const k of ['version', 'url', 'sha256']) {
    if (typeof e[k] !== 'string' || !e[k].trim()) return 'entry 缺 ' + k;
  }
  if (!safeVersion(e.version)) return 'entry.version 不合法';
  if (!isHex64(e.sha256)) return 'entry.sha256 不是 64 位十六进制';
  if (!Number.isInteger(e.size) || e.size <= 0) return 'entry.size 不是正整数';
  if (kind === 'guest-tools') {
    if (typeof e.base_abi !== 'string' || !e.base_abi) return 'entry 缺 base_abi';
    if (typeof e.manifest_url !== 'string' || !e.manifest_url) return 'entry 缺 manifest_url';
    if (!isHex64(e.manifest_sha256)) return 'entry.manifest_sha256 不合法';
    if (!Number.isInteger(e.protocol) || e.protocol <= 0) return 'entry.protocol 不合法';
    if (typeof e.min_host !== 'string' || !e.min_host) return 'entry 缺 min_host';
  }
  if (kind === 'solomni-mini' && e.binary_sha256 && !isHex64(e.binary_sha256)) return 'entry.binary_sha256 不合法';
  return '';
}

function mergeChannel(old, kind, key, entry) {
  const section = SECTIONS[kind];
  if (!section) throw new Error('未知 kind：' + kind);
  if (!key || !key.trim()) throw new Error('key 不能为空');
  const why = validEntry(kind, entry);
  if (why) throw new Error(why);
  const base = old && typeof old === 'object' && !Array.isArray(old) ? JSON.parse(JSON.stringify(old)) : {};
  if (base.schema !== undefined && base.schema !== 1) throw new Error('不认识的频道 schema：' + base.schema);
  const out = { schema: 1, generation: Number.isInteger(base.generation) ? base.generation : 0, targets: {}, guests: {}, solomni_mini: {} };
  for (const [s, name] of Object.entries(SECTIONS)) out[name] = base[name] && typeof base[name] === 'object' ? base[name] : {};
  out[section] = Object.assign({}, out[section], { [key]: entry });
  out.generation = Math.max(Number(out.generation) + 1, Math.floor(Date.now() / 1000));
  return out;
}

function argOf(argv, name) { const i = argv.indexOf(name); return i >= 0 ? argv[i + 1] || '' : ''; }
if (require.main === module) {
  const argv = process.argv.slice(2);
  if (argv[0] !== 'merge') { console.error('用法：node guest-channel.js merge --in <旧.json> --out <新.json> --kind guest-tools|guest-image|solomni-mini --key <键> --entry <entry.json>'); process.exit(2); }
  try {
    const inPath = argOf(argv, '--in');
    const outPath = argOf(argv, '--out');
    const kind = argOf(argv, '--kind');
    const key = argOf(argv, '--key');
    const entryPath = argOf(argv, '--entry');
    if (!outPath || !kind || !key || !entryPath) throw new Error('缺 --out / --kind / --key / --entry');
    const old = inPath && fs.existsSync(inPath) ? JSON.parse(fs.readFileSync(inPath, 'utf8')) : null;
    const entry = JSON.parse(fs.readFileSync(entryPath, 'utf8'));
    const out = mergeChannel(old, kind, key, entry);
    fs.writeFileSync(outPath, JSON.stringify(out, null, 2) + '\n');
    console.log('[guest-channel] ' + kind + '/' + key + ' → generation ' + out.generation);
  } catch (e) { console.error('[guest-channel] ' + e.message); process.exit(1); }
}
module.exports = { mergeChannel, validEntry };
