use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

pub const ARCHIVE_SHA256: &str = "1675ddfb5a853b14b1338b99d22ad28828255b395fbd825103febe9c0ecf7409";
pub const CATALOG_SHA256: &str = "8f78a0d9ec135faf2f4cb2e916586f74baacabc1c2392cb55026641f1b162979";
pub const DRIVERS: [&str; 3] = ["postgres", "mysql", "sqlite"];
const MIB: usize = 1024 * 1024;
pub const MAX_PACKAGE: usize = 64 * MIB;
type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Catalog {
    pub format: u32,
    pub plugins: Vec<Plugin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connector: Option<Connector>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub category: String,
    pub description: String,
    pub default_enabled: bool,
    pub required: Vec<String>,
    pub optional: Vec<String>,
    pub downloads: BTreeMap<String, Download>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Connector {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(flatten)]
    pub download: Download,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Download {
    pub file: String,
    pub size: usize,
    pub sha256: String,
}

pub struct VerifiedRelease {
    catalog: Catalog,
    catalog_bytes: Vec<u8>,
    packages: BTreeMap<String, Vec<u8>>,
}

impl VerifiedRelease {
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }
    pub fn catalog_bytes(&self) -> &[u8] {
        &self.catalog_bytes
    }
    pub fn packages(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.packages
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Only the pinned release can produce the capability accepted by activation.
pub fn verify(file: impl AsRef<Path>) -> Result<VerifiedRelease, String> {
    let path = file.as_ref();
    if !path.is_file() {
        return Err(format!("{} 不是可读的本地文件", path.display()));
    }
    let handle = File::open(path).map_err(|e| format!("{} {e}", path.display()))?;
    let bytes = read_limited(handle, 32 * MIB, "正式归档")?;
    if sha256(&bytes) != ARCHIVE_SHA256 {
        return Err("归档 SHA-256 与 v2.2.0 不符".into());
    }
    let mut archive = open_zip(&bytes)?;
    let catalog_bytes = read_entry(&mut archive, "catalog.json", MIB)?;
    if catalog_bytes.len() != 9298 || sha256(&catalog_bytes) != CATALOG_SHA256 {
        return Err("catalog.json 长度或 SHA-256 与 v2.2.0 不符".into());
    }
    let catalog = validate_catalog(&catalog_bytes)?;
    let connector = official_layout(&catalog)?;
    let mut packages = BTreeMap::new();
    for plugin in &catalog.plugins {
        for (driver, download) in &plugin.downloads {
            let data = read_package(&mut archive, download).map_err(|e| format!("{} {driver} {e}", plugin.id))?;
            packages.insert(download.file.clone(), data);
        }
    }
    let data = read_package(&mut archive, &connector.download)?;
    packages.insert(connector.download.file.clone(), data);
    Ok(VerifiedRelease {
        catalog,
        catalog_bytes,
        packages,
    })
}

fn official_layout(catalog: &Catalog) -> Result<&Connector, String> {
    if catalog.plugins.len() != 10 {
        return Err("v2.2.0 必须包含 10 个插件".into());
    }
    for plugin in &catalog.plugins {
        for driver in DRIVERS {
            if !plugin.downloads.contains_key(driver) {
                return Err(format!("{} 缺少 {driver} 包", plugin.id));
            }
        }
    }
    catalog.connector.as_ref().ok_or_else(|| "缺少独立 connector".into())
}

pub fn validate_catalog(bytes: &[u8]) -> Result<Catalog, String> {
    if bytes.len() > MIB {
        return Err("catalog.json 超过 1 MiB".into());
    }
    let catalog: Catalog = serde_json::from_slice(bytes).map_err(|e| format!("catalog.json 无效 {e}"))?;
    if catalog.format != 1 || catalog.plugins.len() > 256 {
        return Err("catalog.json 仅支持 format 1 和最多 256 个插件".into());
    }
    let mut ids = BTreeSet::new();
    let mut files = BTreeSet::new();
    for plugin in &catalog.plugins {
        if plugin.id == "marketplace" || !ids.insert(&plugin.id) {
            return Err(format!("插件 ID 重复或保留 {}", plugin.id));
        }
        if plugin.downloads.is_empty() {
            return Err(format!("{} 缺少驱动包", plugin.id));
        }
        for (driver, download) in &plugin.downloads {
            if !DRIVERS.contains(&driver.as_str()) {
                return Err(format!("{} 无效驱动 {driver}", plugin.id));
            }
            validate_download(download, &format!("packages/{driver}/"))
                .map_err(|e| format!("{} {driver} {e}", plugin.id))?;
            if !files.insert(&download.file) {
                return Err(format!("路径重复 {}", download.file));
            }
        }
    }
    if let Some(connector) = &catalog.connector {
        if connector.id != "marketplace" {
            return Err("connector ID 应为 marketplace".into());
        }
        validate_download(&connector.download, "packages/")?;
    }
    Ok(catalog)
}

fn validate_download(download: &Download, prefix: &str) -> Result<(), String> {
    let file = &download.file;
    let Some(name) = file.strip_prefix(prefix).and_then(|s| s.strip_suffix(".zip")) else {
        return Err(format!("包路径错误 {file}"));
    };
    if name.is_empty()
        || name.starts_with('.')
        || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
        || !safe_path(file)
    {
        return Err(format!("包路径越界或无效 {file}"));
    }
    if !(1..=MAX_PACKAGE).contains(&download.size) {
        return Err(format!("{file} 大小必须为 1 字节至 64 MiB"));
    }
    if download.sha256.len() != 64 || !download.sha256.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("{file} SHA-256 格式无效"));
    }
    Ok(())
}

fn read_package(archive: &mut Archive<'_>, download: &Download) -> Result<Vec<u8>, String> {
    let file = &download.file;
    let bytes = read_entry(archive, file, download.size.min(MAX_PACKAGE))?;
    if bytes.len() != download.size {
        return Err(format!("{file} 实际大小不符"));
    }
    if !sha256(&bytes).eq_ignore_ascii_case(&download.sha256) {
        return Err(format!("{file} SHA-256 不符"));
    }
    Ok(bytes)
}

fn safe_path(name: &str) -> bool {
    name.len() <= 1024
        && name.split('/').count() <= 64
        && !name.contains(['\\', ':'])
        && !name.chars().any(char::is_control)
        && name.split('/').all(|p| !matches!(p, "" | "." | ".."))
}

fn open_zip(bytes: &[u8]) -> Result<Archive<'_>, String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("ZIP 无效 {e}"))?;
    if archive.len() > 10_000 {
        return Err("ZIP 超过 10000 项".into());
    }
    if archive.has_duplicate_names() {
        return Err("ZIP 路径重复".into());
    }
    archive
        .validate_header_consistency()
        .map_err(|e| format!("ZIP 文件头不一致 {e}"))?;
    if archive
        .has_overlapping_entries()
        .map_err(|e| format!("ZIP 区间无效 {e}"))?
    {
        return Err("ZIP 条目重叠".into());
    }
    let mut entries = BTreeMap::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index_data(index)
            .map_err(|e| format!("ZIP 第 {index} 项无效 {e}"))?;
        let raw = std::str::from_utf8(entry.name_raw()).map_err(|_| format!("ZIP 第 {index} 项路径非 UTF-8"))?;
        let name = raw.strip_suffix('/').unwrap_or(raw);
        if raw != entry.name().map_err(|e| format!("ZIP 路径无效 {e}"))? || !safe_path(name) {
            return Err(format!("ZIP 路径越界或无效 {raw:?}"));
        }
        let kind = entry.unix_mode().unwrap_or_default() & 0o170000;
        if kind != 0 && kind != if entry.is_dir() { 0o040000 } else { 0o100000 } {
            return Err(format!("禁止链接或特殊文件 {name}"));
        }
        if entry.is_dir() && entry.size() != 0 {
            return Err(format!("目录包含数据 {name}"));
        }
        if entries.insert(name.to_owned(), entry.is_dir()).is_some() {
            return Err(format!("ZIP 路径重复 {name}"));
        }
    }
    for name in entries.keys() {
        if name
            .match_indices('/')
            .any(|(i, _)| entries.get(&name[..i]) == Some(&false))
        {
            return Err(format!("ZIP 文件与目录冲突 {name}"));
        }
    }
    Ok(archive)
}

fn read_entry(archive: &mut Archive<'_>, name: &str, limit: usize) -> Result<Vec<u8>, String> {
    let entry = archive.by_name(name).map_err(|e| format!("{name} 无法读取 {e}"))?;
    let size = entry.size();
    let bytes = read_limited(entry, limit, name)?;
    if bytes.len() as u64 != size {
        return Err(format!("{name} 解压大小与声明不符"));
    }
    Ok(bytes)
}

fn read_limited(reader: impl Read, limit: usize, name: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{name} 读取失败 {e}"))?;
    if bytes.len() > limit {
        return Err(format!("{name} 超过 {limit} 字节限制"));
    }
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn fixture(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            archive.start_file(*name, SimpleFileOptions::default()).unwrap();
            archive.write_all(bytes).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    fn sample() -> Value {
        let plugins:Vec<_>=(0..10).map(|i|{
            let downloads:BTreeMap<_,_>=DRIVERS.map(|d|(d,json!({"file":format!("packages/{d}/p{i}.zip"),"size":3,"sha256":sha256(b"abc")}))).into();
            json!({"id":format!("p{i}"),"name":"插件","version":"1","description":"","category":"business","required":[],"optional":[],"default_enabled":true,"downloads":downloads})
        }).collect();
        json!({"format":1,"plugins":plugins,"connector":{"id":"marketplace","name":"市场","version":"1","file":"packages/marketplace.zip","size":3,"sha256":sha256(b"abc")}})
    }

    fn parse(value: &Value) -> Result<Catalog, String> {
        validate_catalog(&serde_json::to_vec(value).unwrap())
    }

    #[test]
    fn partial_drivers_are_valid_only_outside_official_layout() {
        let mut data = sample();
        official_layout(&parse(&data).unwrap()).unwrap();
        data["plugins"][0]["downloads"].as_object_mut().unwrap().remove("mysql");
        assert!(
            official_layout(&parse(&data).unwrap())
                .unwrap_err()
                .contains("p0 缺少 mysql")
        );
    }

    #[test]
    fn catalog_rejects_ambiguous_or_oversized_downloads() {
        for (field, value, reason) in [
            ("size", json!(MAX_PACKAGE + 1), "64 MiB"),
            ("file", json!("packages/mysql/../a.zip"), "越界"),
            ("file", json!("packages/mysql/p1.zip"), "路径重复"),
        ] {
            let mut data = sample();
            data["plugins"][0]["downloads"]["mysql"][field] = value;
            assert!(parse(&data).unwrap_err().contains(reason));
        }
        assert!(validate_catalog(&vec![b' '; MIB + 1]).unwrap_err().contains("1 MiB"));
    }

    #[test]
    fn zip_paths_are_checked_before_entry_reads() {
        let mut bytes = fixture(&[("aa", b"1"), ("bb", b"2")]);
        for i in 0..bytes.len() - 1 {
            if &bytes[i..i + 2] == b"bb" {
                bytes[i..i + 2].copy_from_slice(b"aa");
            }
        }
        assert!(open_zip(&bytes).err().unwrap().contains("重复"));
        let mut bytes = fixture(&[("xx/a", b"1")]);
        for i in 0..bytes.len() - 1 {
            if &bytes[i..i + 2] == b"xx" {
                bytes[i..i + 2].copy_from_slice(b"..");
            }
        }
        assert!(open_zip(&bytes).err().unwrap().contains("越界"));
    }

    #[test]
    fn package_length_and_digest_are_checked_against_actual_bytes() {
        let bytes = fixture(&[("packages/mysql/p0.zip", b"abx")]);
        let mut zip = open_zip(&bytes).unwrap();
        let mut download = parse(&sample()).unwrap().plugins[0].downloads["mysql"].clone();
        assert!(read_package(&mut zip, &download).unwrap_err().contains("SHA-256"));
        download.size = 2;
        assert!(read_package(&mut zip, &download).unwrap_err().contains("超过"));
        download.size = 4;
        assert!(read_package(&mut zip, &download).unwrap_err().contains("实际大小"));
    }
}
