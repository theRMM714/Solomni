//! 目的：work 内容的资产引用与分块清单——小文件是单个内容对象，大文件拆成块并以清单对象入树。
//! 管：资产引用（b:/m:）编码、清单序列化与校验、分块扫描 / 摄取 / 流式预览 / 物化，以及跨实例对象复制。
//! 不管：提交树语义（merge / local）、路径安全（util）、CLI 渲染。
//! 联动：local.rs 的 add / commit / diff / show / restore / push / pull 都经这里读写资产；util.rs 提供原子写与路径守卫。

use crate::util::{nanos, safe_under};
use serde::{Deserialize, Serialize};
use solomni_kernel::kernel::api::hash::{Sha256, content_hash};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

const BLOB: &str = "b";
const CHUNKED: &str = "m";
const MANIFEST_FORMAT: &str = "solomni-chunked-v1";
const IO_CHUNK: usize = 64 * 1024;

/// 目的：提交树里的一条资产引用——`b:<hex>` 是单个内容对象，`m:<hex>` 是分块清单对象。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetRef {
    /// 目的：单个内容对象（小文件），值是对象的 sha256。
    Blob(String),
    /// 目的：分块清单对象（大文件），值是清单对象的 sha256。
    Chunked(String),
}

impl AssetRef {
    /// 目的：把提交树里的字符串解析成资产引用。
    /// 错误：没有前缀、类型不认识或摘要不是 64 位十六进制。
    pub fn parse(text: &str) -> Result<AssetRef, String> {
        let (kind, digest) = text
            .split_once(':')
            .ok_or_else(|| format!("资产引用格式不合法：{text}"))?;
        if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("资产摘要不合法：{text}"));
        }
        match kind {
            BLOB => Ok(AssetRef::Blob(digest.to_string())),
            CHUNKED => Ok(AssetRef::Chunked(digest.to_string())),
            other => Err(format!("资产引用类型不认识：{other}")),
        }
    }
}

/// 目的：分块清单里的一块——内容对象摘要与字节数。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct ChunkEntry {
    hash: String,
    size: u64,
}

/// 目的：一份大文件的分块清单（存在内容对象库里，树里只记它的摘要）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Manifest {
    format: String,
    size: u64,
    chunk_bytes: u64,
    chunks: Vec<ChunkEntry>,
}

/// 目的：一份磁盘内容按当前限额算出的资产引用、大小与可选预览。
pub struct Scan {
    /// 目的：提交树里该写入的资产引用（`b:` 或 `m:`）。
    pub hash: String,
    /// 目的：文件字节数。
    pub size: u64,
    /// 目的：可选的文本预览（`preview_limit` 内）；二进制与超限预览 = None。
    pub text: Option<String>,
}

fn hex_ok(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn validate_manifest(m: &Manifest) -> Result<(), String> {
    if m.format != MANIFEST_FORMAT {
        return Err(format!("分块清单格式不认识：{}", m.format));
    }
    if m.chunk_bytes == 0 {
        return Err("分块清单的 chunk_bytes 不能为 0".to_string());
    }
    if m.chunks.is_empty() {
        return Err("分块清单不能为空".to_string());
    }
    let last = m.chunks.len() - 1;
    let mut total: u64 = 0;
    for (i, c) in m.chunks.iter().enumerate() {
        if !hex_ok(&c.hash) {
            return Err(format!("分块清单里的块指纹不合法：{}", c.hash));
        }
        if c.size == 0 || c.size > m.chunk_bytes {
            return Err(format!("分块清单里的块大小不合法：{}", c.size));
        }
        if i < last && c.size != m.chunk_bytes {
            return Err("分块清单的非末尾块大小必须等于 chunk_bytes".to_string());
        }
        total = total
            .checked_add(c.size)
            .ok_or_else(|| "分块清单的总大小溢出".to_string())?;
    }
    if total != m.size {
        return Err(format!("分块清单的总大小不符：{total} != {}", m.size));
    }
    Ok(())
}

fn manifest_bytes(m: &Manifest) -> Result<Vec<u8>, String> {
    serde_json::to_vec(m).map_err(|e| format!("分块清单序列化失败：{e}"))
}

fn read_manifest(objects: &Path, digest: &str) -> Result<Manifest, String> {
    let bytes =
        fs::read(objects.join(digest)).map_err(|e| format!("读分块清单对象 {digest} 失败：{e}"))?;
    if content_hash(&bytes) != digest {
        return Err(format!("分块清单对象指纹不符：{digest}"));
    }
    let m: Manifest = serde_json::from_slice(&bytes)
        .map_err(|e| format!("分块清单对象不是合法 JSON：{digest}：{e}"))?;
    validate_manifest(&m)?;
    Ok(m)
}

fn store_bytes(objects: &Path, digest: &str, bytes: &[u8]) -> Result<(), String> {
    let dest = objects.join(digest);
    if dest.exists() {
        return Ok(());
    }
    let tmp = objects.join(format!(".tmp-{}-{}", std::process::id(), nanos()));
    let result = (|| -> Result<(), String> {
        let mut f = fs::File::create(&tmp).map_err(|e| format!("创建对象临时文件失败：{e}"))?;
        f.write_all(bytes).map_err(|e| format!("写对象失败：{e}"))?;
        f.sync_all().map_err(|e| format!("同步对象失败：{e}"))?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    match fs::rename(&tmp, &dest) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            if dest.exists() {
                Ok(())
            } else {
                Err(format!("落对象失败：{e}"))
            }
        }
    }
}

fn push_preview(preview: &mut Vec<u8>, buf: &[u8], limit: usize) {
    if preview.len() >= limit {
        return;
    }
    let take = (limit - preview.len()).min(buf.len());
    preview.extend_from_slice(&buf[..take]);
}

fn text_of(preview: Vec<u8>, preview_limit: Option<usize>) -> Option<String> {
    match preview_limit {
        None => None,
        Some(_) => {
            if preview.contains(&0) {
                None
            } else {
                String::from_utf8(preview).ok()
            }
        }
    }
}

/// 目的：按当前限额扫描磁盘文件——小文件是单个内容对象指纹，大文件是分块清单指纹。
/// 参数：`preview_limit` = 需要文本预览的字节上限（None = 不读预览）。
/// 错误：读不动、分块参数非法或序列化失败如实报错。
pub fn scan_path(
    path: &Path,
    preview_limit: Option<usize>,
    threshold: u64,
    chunk_bytes: u64,
) -> Result<Scan, String> {
    let mut file =
        fs::File::open(path).map_err(|e| format!("打开文件失败 {}：{e}", path.display()))?;
    let size = file
        .metadata()
        .map_err(|e| format!("读文件信息失败 {}：{e}", path.display()))?
        .len();
    let limit = preview_limit.unwrap_or(0);
    let mut preview: Vec<u8> = Vec::new();
    if size <= threshold {
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; IO_CHUNK];
        let mut total = 0u64;
        loop {
            let n = file
                .read(&mut buf)
                .map_err(|e| format!("读文件失败 {}：{e}", path.display()))?;
            if n == 0 {
                break;
            }
            total += n as u64;
            hasher.update(&buf[..n]);
            push_preview(&mut preview, &buf[..n], limit);
        }
        let text = text_of(preview, preview_limit);
        return Ok(Scan {
            hash: format!("{BLOB}:{}", hasher.finish_hex()),
            size: total,
            text,
        });
    }
    let chunk = usize::try_from(chunk_bytes).map_err(|_| "分块大小超出本机地址空间".to_string())?;
    if chunk == 0 {
        return Err("分块大小不能为 0".to_string());
    }
    let mut chunks: Vec<ChunkEntry> = Vec::new();
    let mut total = 0u64;
    let mut buf = vec![0u8; chunk];
    loop {
        let mut filled = 0usize;
        while filled < chunk {
            let n = file
                .read(&mut buf[filled..])
                .map_err(|e| format!("读文件失败 {}：{e}", path.display()))?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        if filled == 0 {
            break;
        }
        total += filled as u64;
        chunks.push(ChunkEntry {
            hash: content_hash(&buf[..filled]),
            size: filled as u64,
        });
        push_preview(&mut preview, &buf[..filled], limit);
        if filled < chunk {
            break;
        }
    }
    let manifest = Manifest {
        format: MANIFEST_FORMAT.to_string(),
        size: total,
        chunk_bytes,
        chunks,
    };
    let bytes = manifest_bytes(&manifest)?;
    let text = text_of(preview, preview_limit);
    Ok(Scan {
        hash: format!("{CHUNKED}:{}", content_hash(&bytes)),
        size: total,
        text,
    })
}

fn oversize(source: &Path, size: u64, max_bytes: u64) -> String {
    format!(
        "提交被拒（文件过大）：{}（{size} 字节，上限 {max_bytes} 字节）",
        source.display()
    )
}

/// 目的：把磁盘文件按限额摄取进对象库——小文件写单个对象，大文件写块对象与清单对象；返回资产引用与大小。
/// 错误：超过单文件上限、读失败或写对象失败如实报错。
pub fn ingest_path(
    objects: &Path,
    source: &Path,
    max_bytes: u64,
    threshold: u64,
    chunk_bytes: u64,
) -> Result<(String, u64), String> {
    fs::create_dir_all(objects).map_err(|e| format!("建对象目录失败：{e}"))?;
    let declared = fs::metadata(source)
        .map_err(|e| format!("读文件信息失败 {}：{e}", source.display()))?
        .len();
    if declared > max_bytes {
        return Err(oversize(source, declared, max_bytes));
    }
    if declared <= threshold {
        let (hex, size) = crate::util::ingest_file(objects, source, max_bytes)?;
        return Ok((format!("{BLOB}:{hex}"), size));
    }
    let chunk = usize::try_from(chunk_bytes).map_err(|_| "分块大小超出本机地址空间".to_string())?;
    if chunk == 0 {
        return Err("分块大小不能为 0".to_string());
    }
    let mut file =
        fs::File::open(source).map_err(|e| format!("打开文件失败 {}：{e}", source.display()))?;
    let mut chunks: Vec<ChunkEntry> = Vec::new();
    let mut total = 0u64;
    let mut buf = vec![0u8; chunk];
    loop {
        let mut filled = 0usize;
        while filled < chunk {
            let n = file
                .read(&mut buf[filled..])
                .map_err(|e| format!("读文件失败 {}：{e}", source.display()))?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        if filled == 0 {
            break;
        }
        total += filled as u64;
        if total > max_bytes {
            return Err(oversize(source, total, max_bytes));
        }
        let hash = content_hash(&buf[..filled]);
        store_bytes(objects, &hash, &buf[..filled])?;
        chunks.push(ChunkEntry {
            hash,
            size: filled as u64,
        });
        if filled < chunk {
            break;
        }
    }
    let manifest = Manifest {
        format: MANIFEST_FORMAT.to_string(),
        size: total,
        chunk_bytes,
        chunks,
    };
    let bytes = manifest_bytes(&manifest)?;
    let digest = content_hash(&bytes);
    store_bytes(objects, &digest, &bytes)?;
    Ok((format!("{CHUNKED}:{digest}"), total))
}

/// 目的：取资产总字节数（blob 看对象大小，chunked 看清单 size）。
pub fn asset_size(objects: &Path, asset: &str) -> Result<u64, String> {
    match AssetRef::parse(asset)? {
        AssetRef::Blob(d) => fs::metadata(objects.join(&d))
            .map(|m| m.len())
            .map_err(|e| format!("读对象 {d} 失败：{e}")),
        AssetRef::Chunked(d) => Ok(read_manifest(objects, &d)?.size),
    }
}

/// 目的：流式读取资产开头的 `limit` 字节（预览用），同时返回整份大小。
/// 约束：只按预览窗口读块，不把整份资产读进内存。
pub fn asset_head(objects: &Path, asset: &str, limit: usize) -> Result<(u64, Vec<u8>), String> {
    match AssetRef::parse(asset)? {
        AssetRef::Blob(d) => {
            let path = objects.join(&d);
            let size = fs::metadata(&path)
                .map_err(|e| format!("读对象 {d} 失败：{e}"))?
                .len();
            let mut head = Vec::new();
            if limit > 0 {
                let file = fs::File::open(&path).map_err(|e| format!("读对象 {d} 失败：{e}"))?;
                file.take(limit as u64)
                    .read_to_end(&mut head)
                    .map_err(|e| format!("读对象 {d} 失败：{e}"))?;
            }
            Ok((size, head))
        }
        AssetRef::Chunked(d) => {
            let m = read_manifest(objects, &d)?;
            let want = usize::try_from(m.size.min(limit as u64)).unwrap_or(usize::MAX);
            let mut out = Vec::with_capacity(want);
            for c in &m.chunks {
                if out.len() >= want {
                    break;
                }
                let need = (want - out.len()).min(c.size as usize);
                if need == 0 {
                    break;
                }
                let path = objects.join(&c.hash);
                let mut file =
                    fs::File::open(&path).map_err(|e| format!("读块对象 {} 失败：{e}", c.hash))?;
                let start = out.len();
                out.resize(start + need, 0);
                file.read_exact(&mut out[start..])
                    .map_err(|e| format!("读块对象 {} 失败：{e}", c.hash))?;
            }
            Ok((m.size, out))
        }
    }
}

fn copy_file_if_missing(src: &Path, dst: &Path) -> Result<(), String> {
    if dst.exists() {
        return Ok(());
    }
    if !src.exists() {
        return Err(format!("缺少内容对象：{}", src.display()));
    }
    let tmp = dst.with_file_name(format!(".tmp-{}-{}", std::process::id(), nanos()));
    fs::copy(src, &tmp).map_err(|e| format!("复制对象失败：{e}"))?;
    match fs::rename(&tmp, dst) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            if dst.exists() {
                Ok(())
            } else {
                Err(format!("落对象失败：{e}"))
            }
        }
    }
}

/// 目的：确保一个资产在目标对象库可达——blob 复制单个对象，chunked 复制清单与全部块对象。
pub fn copy_asset_objects(
    src_objects: &Path,
    dst_objects: &Path,
    asset: &str,
) -> Result<(), String> {
    fs::create_dir_all(dst_objects).map_err(|e| format!("建对象目录失败：{e}"))?;
    match AssetRef::parse(asset)? {
        AssetRef::Blob(d) => copy_file_if_missing(&src_objects.join(&d), &dst_objects.join(&d)),
        AssetRef::Chunked(d) => {
            let m = read_manifest(src_objects, &d)?;
            copy_file_if_missing(&src_objects.join(&d), &dst_objects.join(&d))?;
            for c in &m.chunks {
                copy_file_if_missing(&src_objects.join(&c.hash), &dst_objects.join(&c.hash))?;
            }
            Ok(())
        }
    }
}

/// 目的：把资产按块流式铺到工作根的相对路径（安全、原子替换）。
/// 约束：chunked 资产逐块校验块指纹与大小后才落盘；写入过程中只占一块大小的内存。
pub fn materialize(objects: &Path, asset: &str, root: &Path, rel: &str) -> Result<(), String> {
    let reference = AssetRef::parse(asset)?;
    let dest = safe_under(root, rel)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("建父目录失败：{e}"))?;
    }
    let tmp = dest.with_file_name(format!(
        ".{}.tmp-{}-{}",
        dest.file_name().and_then(|s| s.to_str()).unwrap_or("work"),
        std::process::id(),
        nanos()
    ));
    let result = (|| -> Result<(), String> {
        let mut out = fs::File::create(&tmp).map_err(|e| format!("创建临时文件失败：{e}"))?;
        match &reference {
            AssetRef::Blob(d) => {
                let mut src =
                    fs::File::open(objects.join(d)).map_err(|e| format!("读对象 {d} 失败：{e}"))?;
                std::io::copy(&mut src, &mut out).map_err(|e| format!("读对象 {d} 失败：{e}"))?;
            }
            AssetRef::Chunked(d) => {
                let m = read_manifest(objects, d)?;
                for c in &m.chunks {
                    let bytes = fs::read(objects.join(&c.hash))
                        .map_err(|e| format!("读块对象 {} 失败：{e}", c.hash))?;
                    if bytes.len() as u64 != c.size {
                        return Err(format!(
                            "块对象大小不符：{}（{} != {}）",
                            c.hash,
                            bytes.len(),
                            c.size
                        ));
                    }
                    if content_hash(&bytes) != c.hash {
                        return Err(format!("块对象指纹不符：{}", c.hash));
                    }
                    out.write_all(&bytes)
                        .map_err(|e| format!("写块 {} 失败：{e}", c.hash))?;
                }
            }
        }
        out.sync_all()
            .map_err(|e| format!("同步临时文件失败：{e}"))?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if dest.exists() {
        let _ = fs::remove_file(&dest);
    }
    fs::rename(&tmp, &dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("铺文件失败：{e}")
    })?;
    Ok(())
}
