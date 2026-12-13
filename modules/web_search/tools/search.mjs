#!/usr/bin/env node
// 目的：web_search 的检索工具——一次一个查询，按配置里的服务商调官方检索 API，统一成结构化结果。
// 管：读 $HOME/config.json、从环境变量取 key、组装请求、解析结果、超时与错误、可选把完整结果写 out。
// 不管：配置表单的读写（核心）；搜索结果的缓存 / 排名 / 去重策略；网页抓取（服务商自己返回正文才带）。
// 约束：零第三方依赖（只用 node 内置）；key 只从环境变量读，不进日志、不回显。
import { readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const TIMEOUT_MS = 15000;
const DEFAULT_LIMIT = 5;
const STDOUT_CONTENT_CHARS = 600;
const STDOUT_SUMMARY_CHARS = 300;
const STDOUT_SNIPPET_CHARS = 300;
const FILE_CONTENT_CHARS = 20000;
const FILE_SUMMARY_CHARS = 2000;

const PROVIDERS = {
  deepseek: {
    label: "DeepSeek",
    origin: "https://api.deepseek.com",
    path: "/v1/tools/search",
    key_env: "DEEPSEEK_API_KEY",
    key_required: true,
    content: true,
  },
  firecrawl: {
    label: "Firecrawl",
    origin: "https://api.firecrawl.dev",
    path: "/v2/search",
    key_env: "FIRECRAWL_API_KEY",
    key_required: false,
    content: true,
  },
  brave: {
    label: "Brave",
    origin: "https://api.search.brave.com",
    path: "/res/v1/web/search",
    key_env: "BRAVE_API_KEY",
    key_required: true,
    content: false,
  },
  tavily: {
    label: "Tavily",
    origin: "https://api.tavily.com",
    path: "/search",
    key_env: "TAVILY_API_KEY",
    key_required: true,
    content: true,
  },
  exa: {
    label: "Exa",
    origin: "https://api.exa.ai",
    path: "/search",
    key_env: "EXA_API_KEY",
    key_required: true,
    content: true,
  },
  custom: {
    label: "自定义",
    origin: "",
    path: "",
    key_env: "WEB_SEARCH_API_KEY",
    key_required: true,
    content: true,
  },
};

const DEFAULTS = {
  provider: "deepseek",
  base_url: "",
  endpoint: "",
  limit: DEFAULT_LIMIT,
  content: false,
};

function join_url(origin, path) {
  return origin.replace(/\/+$/, "") + "/" + path.replace(/^\/+/, "");
}

function fail(message, code = 1) {
  process.stderr.write("web_search: " + message + "\n");
  process.exit(code);
}

function usage(message) {
  fail(message, 2);
}

function text(value) {
  return typeof value === "string" ? value : "";
}

function cut(value, max) {
  const s = text(value);
  return s.length > max ? s.slice(0, max) : s;
}

function read_config() {
  const home = process.env.HOME || process.env.USERPROFILE || homedir();
  const file = join(home, "config.json");
  let raw;
  try {
    raw = readFileSync(file, "utf8");
  } catch (e) {
    if (e && e.code === "ENOENT") return { ...DEFAULTS };
    fail("读不了模块配置 " + file + "：" + (e && e.message ? e.message : e));
  }
  let parsed;
  try {
    parsed = JSON.parse(raw);
  } catch (e) {
    fail("模块配置不是合法 JSON：" + (e && e.message ? e.message : e));
  }
  if (!parsed || parsed.version !== 1) {
    fail("模块配置 version 不是 1（当前契约）：在模块页重置或重新保存");
  }
  const values = parsed.values && typeof parsed.values === "object" ? parsed.values : {};
  return { ...DEFAULTS, ...values };
}

function read_stdin() {
  try {
    return readFileSync(0, "utf8");
  } catch (e) {
    usage("读不了 stdin：" + (e && e.message ? e.message : e));
  }
}

function normalize_limit(value, fallback) {
  if (value === undefined || value === null) return fallback;
  if (!Number.isInteger(value) || value < 1 || value > 10) {
    usage("limit 必须是 1..10 的整数");
  }
  return value;
}

function provider_config(cfg) {
  const provider = text(cfg.provider) || DEFAULTS.provider;
  const meta = PROVIDERS[provider];
  if (!meta) {
    fail("配置里的服务商不认识：" + provider + "（可选：" + Object.keys(PROVIDERS).join(" / ") + "）");
  }
  const base_url = text(cfg.base_url).trim();
  const endpoint = text(cfg.endpoint).trim();
  let url;
  if (provider === "custom") {
    if (!endpoint) {
      fail("自定义服务商需要在模块配置里填完整请求 URL（endpoint）");
    }
    url = endpoint;
  } else {
    const origin = base_url || meta.origin;
    if (base_url && (base_url.includes("?") || base_url.includes("#"))) {
      fail("base_url 只填服务商根地址，不要带查询或片段");
    }
    if (base_url.replace(/\/+$/, "").endsWith(meta.path)) {
      fail("base_url 是根地址，不要填到具体接口；完整端点请用自定义服务商 + endpoint");
    }
    url = join_url(origin, meta.path);
  }
  const key = text(process.env[meta.key_env]).trim();
  if (meta.key_required && !key) {
    fail(meta.label + " 需要 " + meta.key_env + "：在模块配置的凭据里填，或换一个服务商");
  }
  return { provider, meta, url, key, base_url, endpoint };
}

async function call_json(label, url, init, secret) {
  const scrub = (value) =>
    secret ? String(value).split(secret).join("***") : String(value);
  let res;
  try {
    res = await fetch(url, { ...init, signal: AbortSignal.timeout(TIMEOUT_MS) });
  } catch (e) {
    const reason = e && e.name === "TimeoutError" ? "请求超时（15 秒）" : "网络请求失败（会话可能没开联网）：" + (e && e.message ? e.message : e);
    fail(label + "：" + reason);
  }
  const body = await res.text();
  if (!res.ok) {
    const detail = cut(scrub(body).replace(/\s+/g, " ").trim(), 300);
    let hint = "";
    if (res.status === 401 || res.status === 403) hint = "（key 可能无效或没配置）";
    if (res.status === 429) hint = "（额度用完或频率受限）";
    if (res.status >= 500) hint = "（服务商临时故障，稍后重试）";
    fail(label + " 返回 HTTP " + res.status + hint + "：" + detail);
  }
  try {
    return JSON.parse(body);
  } catch (e) {
    fail(label + " 返回的不是 JSON：" + cut(scrub(body).replace(/\s+/g, " "), 300));
  }
}

function results_of(label, data) {
  const rows = data && data.results;
  if (!Array.isArray(rows)) fail(label + " 的响应缺 results 数组");
  return rows;
}

function request_for(cfg, query, limit, content) {
  const { provider, meta, url, key } = cfg;
  const headers = {};
  const json = { "content-type": "application/json" };
  if (provider === "deepseek" || provider === "custom") {
    return {
      url,
      init: {
        method: "POST",
        headers: { ...json, authorization: "Bearer " + key },
        body: JSON.stringify({ query, count: limit, need_content: content }),
      },
      label: meta.label,
      parse: (data) => results_of(meta.label, data),
      content: meta.content,
    };
  }
  if (provider === "firecrawl") {
    if (key) headers.authorization = "Bearer " + key;
    const body = { query, limit };
    if (content) body.scrapeOptions = { formats: ["markdown"] };
    return {
      url,
      init: { method: "POST", headers: { ...json, ...headers }, body: JSON.stringify(body) },
      label: meta.label,
      parse: (data) => {
        const rows = (data && data.data && data.data.web) || (data && data.web) || (data && data.data);
        if (!Array.isArray(rows)) fail(meta.label + " 的响应缺 data.web 数组");
        return rows;
      },
      content: meta.content,
    };
  }
  if (provider === "brave") {
    const u = new URL(url);
    u.searchParams.set("q", query);
    u.searchParams.set("count", String(limit));
    return {
      url: u.toString(),
      init: {
        method: "GET",
        headers: { accept: "application/json", "x-subscription-token": key },
      },
      label: meta.label,
      parse: (data) => {
        const rows = data && data.web && data.web.results;
        if (!Array.isArray(rows)) fail(meta.label + " 的响应缺 web.results 数组");
        return rows;
      },
      content: meta.content,
    };
  }
  if (provider === "tavily") {
    return {
      url,
      init: {
        method: "POST",
        headers: { ...json, authorization: "Bearer " + key },
        body: JSON.stringify({ query, max_results: limit, include_raw_content: content }),
      },
      label: meta.label,
      parse: (data) => results_of(meta.label, data),
      content: meta.content,
    };
  }
  if (provider === "exa") {
    const body = { query, numResults: limit };
    if (content) body.contents = { text: true };
    return {
      url,
      init: {
        method: "POST",
        headers: { ...json, "x-api-key": key },
        body: JSON.stringify(body),
      },
      label: meta.label,
      parse: (data) => results_of(meta.label, data),
      content: meta.content,
    };
  }
  fail("服务商没有接上适配器：" + provider);
}

function map_row(provider, row, contentRequested) {
  const title = cut(row.title || row.name, 300);
  const url = cut(row.url || row.link, 2000);
  if (!url) return null;
  let snippet = "";
  let summary = "";
  let content = "";
  let published = "";
  let site = "";
  let score;
  if (provider === "deepseek" || provider === "custom") {
    snippet = text(row.snippet);
    summary = text(row.summary);
    content = text(row.content);
    published = text(row.date);
    site = text(row.site_name);
    score = typeof row.rerank_score === "number" ? row.rerank_score : undefined;
  } else if (provider === "firecrawl") {
    snippet = text(row.description);
    content = text(row.markdown);
  } else if (provider === "brave") {
    snippet = text(row.description);
  } else if (provider === "tavily") {
    snippet = text(row.content);
    content = text(row.raw_content);
    score = typeof row.score === "number" ? row.score : undefined;
  } else if (provider === "exa") {
    snippet = text(row.text);
    content = text(row.text);
    published = text(row.publishedDate);
    score = typeof row.score === "number" ? row.score : undefined;
  }
  if (!contentRequested) content = "";
  return { title, url, snippet, summary, content, published, site, score };
}

function trim_row(row, contentChars, summaryChars, snippetChars) {
  const out = { title: row.title, url: row.url, snippet: cut(row.snippet, snippetChars) };
  if (row.summary) out.summary = cut(row.summary, summaryChars);
  if (row.content) out.content = cut(row.content, contentChars);
  if (row.published) out.published = row.published;
  if (row.site) out.site = row.site;
  if (row.score !== undefined) out.score = row.score;
  return out;
}

async function main() {
  const raw = read_stdin().trim();
  if (!raw) usage("stdin 需要一个 JSON 参数对象");
  let args;
  try {
    args = JSON.parse(raw);
  } catch (e) {
    usage("stdin 不是合法 JSON：" + (e && e.message ? e.message : e));
  }
  if (!args || typeof args !== "object" || Array.isArray(args)) usage("stdin 必须是 JSON 对象");
  const query = text(args.query).trim();
  if (!query) usage("缺少参数 query");
  if (query.length > 512) usage("query 太长（> 512 字符）");
  const out = args.out === undefined || args.out === null ? "" : String(args.out).trim();

  const cfg = read_config();
  const limit = normalize_limit(args.limit, normalize_limit(cfg.limit, DEFAULT_LIMIT));
  const content = typeof args.content === "boolean" ? args.content : cfg.content === true;
  const resolved = provider_config(cfg);
  const req = request_for(resolved, query, limit, content);
  const data = await call_json(req.label, req.url, req.init, resolved.key);
  const rows = req.parse(data);

  const notes = [];
  if (content && !req.content) notes.push(req.label + " 不返回正文，已只给摘要");
  if (resolved.provider === "firecrawl" && !resolved.key) {
    notes.push("Firecrawl 未配置 key，使用匿名额度（按 IP 限流）");
  }

  const seen = new Set();
  const mapped = [];
  for (const row of rows) {
    const item = map_row(resolved.provider, row, content && req.content);
    if (!item || seen.has(item.url)) continue;
    seen.add(item.url);
    mapped.push(item);
    if (mapped.length >= limit) break;
  }
  if (mapped.length === 0) {
    notes.push("服务商返回 0 条结果");
  }

  const full = {
    provider: resolved.provider,
    query,
    limit,
    content: content && req.content,
    results: mapped.map((r) => trim_row(r, FILE_CONTENT_CHARS, FILE_SUMMARY_CHARS, 1000)),
    notes,
  };
  if (out) {
    try {
      writeFileSync(out, JSON.stringify(full, null, 2) + "\n", "utf8");
      notes.push("完整结果已写到 " + out);
    } catch (e) {
      fail("写不了结果文件 " + out + "：" + (e && e.message ? e.message : e));
    }
  }

  const shown = {
    provider: full.provider,
    query: full.query,
    limit: full.limit,
    content: full.content,
    results: mapped.map((r) =>
      trim_row(r, STDOUT_CONTENT_CHARS, STDOUT_SUMMARY_CHARS, STDOUT_SNIPPET_CHARS),
    ),
    notes,
  };
  process.stdout.write(JSON.stringify(shown, null, 2) + "\n");
}

main().catch((e) => fail("未预期的错误：" + (e && e.stack ? e.stack : e)));
