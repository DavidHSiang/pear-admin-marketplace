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
            inspect_plugin(&data)
                .and_then(|actual| compare_manifest(plugin, &actual))
                .map_err(|e| format!("{} {driver} {} {e}", plugin.id, download.file))?;
            packages.insert(download.file.clone(), data);
        }
    }
    let data = read_package(&mut archive, &connector.download)?;
    verify_connector(connector, &data)?;
    packages.insert(connector.download.file.clone(), data);
    Ok(VerifiedRelease {
        catalog,
        catalog_bytes,
        packages,
    })
}

pub(crate) fn verify_connector(connector: &Connector, data: &[u8]) -> Result<(), String> {
    let actual = inspect_package(data, true).map_err(|e| format!("connector {} {e}", connector.download.file))?;
    if actual.id != connector.id
        || actual.name != connector.name
        || actual.version != connector.version
        || actual.category != "extension"
        || !actual.default_enabled
        || !actual.required.is_empty()
        || !actual.optional.is_empty()
    {
        return Err(format!(
            "connector {} 的 plugin.toml 与 v2.2.0 入口不符",
            connector.download.file
        ));
    }
    Ok(())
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
    validate_catalog_with_private(bytes, &[])
}

// Private dependencies participate in graph checks only, never in the returned catalog.
pub(crate) fn validate_catalog_with_private(bytes: &[u8], private: &[Plugin]) -> Result<Catalog, String> {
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
        validate_metadata(plugin)?;
        let module = module_name(&plugin.id);
        if module == "marketplace" || (module == "photo" && plugin.id != "photo") || !ids.insert(&plugin.id) {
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
    validate_graph(&catalog.plugins, private)?;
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

// The v2.2.0 client only reads classic archives and compares the declared name count.
fn classic_entry_count(bytes: &[u8]) -> Result<usize, String> {
    const END: usize = 22;
    let tail = &bytes[bytes.len().saturating_sub(END + u16::MAX as usize)..];
    let offset = tail
        .windows(END)
        .enumerate()
        .rev()
        .find_map(|(pos, entry)| {
            let comment = u16::from_le_bytes([entry[20], entry[21]]) as usize;
            (entry.starts_with(b"PK\x05\x06") && pos + END + comment == tail.len()).then_some(pos)
        })
        .ok_or("无效的 ZIP 结束记录")?;
    let absolute = bytes.len() - tail.len() + offset;
    if absolute >= 20 && bytes[absolute - 20..].starts_with(b"PK\x06\x07") {
        return Err("v2.2.0 不支持 ZIP64".into());
    }
    let count = u16::from_le_bytes([tail[offset + 10], tail[offset + 11]]) as usize;
    if count > 10_000 {
        return Err("ZIP 超过 10000 项".into());
    }
    Ok(count)
}

fn open_zip(bytes: &[u8]) -> Result<Archive<'_>, String> {
    let count = classic_entry_count(bytes)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("ZIP 无效 {e}"))?;
    if archive.has_duplicate_names() {
        return Err("ZIP 路径重复".into());
    }
    if archive.len() != count {
        return Err("ZIP 结束记录与实际条目数不一致".into());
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
#[derive(Deserialize)]
struct Manifest {
    plugin: Metadata,
    #[serde(default)]
    dependencies: Dependencies,
    #[serde(default)]
    cargo: Cargo,
    #[serde(default, rename = "local")]
    _local: Local,
}

#[derive(Deserialize)]
struct Metadata {
    kind: Option<String>,
    id: String,
    name: String,
    version: String,
    category: Option<String>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    default_enabled: bool,
    #[serde(default)]
    standalone: bool,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Dependencies {
    required: Vec<String>,
    optional: Vec<String>,
}

#[derive(Deserialize, Default)]
struct Cargo {
    #[serde(default)]
    dependencies: toml::Table,
}

#[derive(Deserialize, Default)]
struct Local {
    #[serde(rename = "service")]
    _service: Option<String>,
}

/// Inspect a single untrusted variant. Its driver and published path come from the uploader.
pub fn inspect_plugin(bytes: &[u8]) -> Result<Plugin, String> {
    inspect_package(bytes, false)
}

fn inspect_package(bytes: &[u8], connector: bool) -> Result<Plugin, String> {
    if bytes.len() > MAX_PACKAGE {
        return Err("插件包超过 64 MiB".into());
    }
    let mut archive = open_zip(bytes)?;
    let mut root = None;
    let mut manifest = None;
    let mut source = false;
    let mut remaining = 128 * MIB;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| format!("ZIP 第 {i} 项无效 {e}"))?;
        let path = entry
            .name()
            .map_err(|e| format!("ZIP 第 {i} 项路径无效 {e}"))?
            .into_owned();
        let (dir, relative) = path.split_once('/').ok_or_else(|| format!("{path} 缺少顶层目录"))?;
        if root.get_or_insert_with(|| dir.to_owned()) != dir {
            return Err(format!("{path} 存在多个顶层目录"));
        }
        if entry.is_dir() {
            continue;
        }
        let size = entry.size();
        let limit = remaining.min(32 * MIB);
        if size > limit as u64 {
            return Err(format!("{path} 超过解压限制，单项 32 MiB、累计 128 MiB"));
        }
        let data = read_limited(entry, limit, &path)?;
        if data.len() as u64 != size {
            return Err(format!("{path} 解压大小不符"));
        }
        remaining -= data.len();
        match relative {
            "plugin.toml" => manifest = Some(data),
            "src/mod.rs" => {
                std::str::from_utf8(&data).map_err(|_| format!("{path} 非 UTF-8"))?;
                source = true;
            }
            _ => {}
        }
    }
    if !source {
        return Err("缺少 src/mod.rs".into());
    }
    let manifest = manifest.ok_or("缺少 plugin.toml")?;
    let text = std::str::from_utf8(&manifest).map_err(|_| "plugin.toml 非 UTF-8")?;
    let manifest: Manifest = toml::from_str(text).map_err(|e| format!("plugin.toml 无效 {}", e.message()))?;
    let m = manifest.plugin;
    if m.kind.as_deref().is_some_and(|kind| kind != "plugin") {
        return Err("功能插件包类型不匹配".into());
    }
    if root.as_deref() != Some(m.id.as_str()) {
        return Err(format!("顶层目录与 plugin.toml 的 id {} 不一致", m.id));
    }
    // The v2.2.0 plugin init command also emits standalone = true for ordinary bundles.
    if (connector && !m.standalone) || (module_name(&m.id) == "marketplace") != connector {
        return Err("plugin.toml 独立入口与普通插件不可混用".into());
    }
    let plugin = Plugin {
        id: m.id,
        name: m.name,
        version: m.version,
        category: m.category.unwrap_or_else(|| "business".into()),
        description: m.description,
        default_enabled: m.default_enabled,
        required: manifest.dependencies.required,
        optional: manifest.dependencies.optional,
        downloads: BTreeMap::new(),
    };
    validate_metadata(&plugin)?;
    validate_cargo(&manifest.cargo.dependencies)?;
    Ok(plugin)
}

pub(crate) fn compare_manifest(expected: &Plugin, actual: &Plugin) -> Result<(), String> {
    for (field, matches) in [
        ("id", expected.id == actual.id),
        ("name", expected.name == actual.name),
        ("version", expected.version == actual.version),
        ("category", expected.category == actual.category),
        ("required", expected.required == actual.required),
        ("optional", expected.optional == actual.optional),
        ("default_enabled", expected.default_enabled == actual.default_enabled),
    ] {
        if !matches {
            return Err(format!("plugin.toml 的 {field} 与目录不一致"));
        }
    }
    Ok(())
}

pub fn validate_id(id: &str) -> Result<(), String> {
    if id.len() > 64
        || !id.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(format!(
            "ID 无效 {id:?}，应以字母开头，仅限英文字母、数字、短横线和下划线，最长 64 位"
        ));
    }
    Ok(())
}

pub fn module_name(id: &str) -> String {
    id.to_ascii_lowercase().replace('-', "_")
}

fn validate_metadata(plugin: &Plugin) -> Result<(), String> {
    let id = &plugin.id;
    validate_id(id)?;
    for (field, value) in [("name", &plugin.name), ("version", &plugin.version)] {
        if value.trim().is_empty()
            || value
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            return Err(format!("{id} 的 {field} 必须是非空单行文本"));
        }
    }
    if !matches!(plugin.category.as_str(), "business" | "example" | "extension") {
        return Err(format!("{id} 的 category 无效"));
    }
    let mut deps = BTreeSet::new();
    for dep in plugin.required.iter().chain(&plugin.optional) {
        validate_id(dep)?;
        if !deps.insert(dep) {
            return Err(format!("{id} 重复依赖 {dep}"));
        }
    }
    Ok(())
}

fn validate_cargo(dependencies: &toml::Table) -> Result<(), String> {
    for (name, spec) in dependencies {
        validate_id(name)?;
        let version = spec.as_str().or_else(|| spec.get("version")?.as_str());
        if version.is_none_or(|v| v.trim().is_empty()) {
            return Err(format!("Cargo 依赖 {name} 缺少版本号"));
        }
        if let Some(table) = spec.as_table() {
            for (field, value) in table {
                let valid = match field.as_str() {
                    "version" => true,
                    "package" => validate_id(value.as_str().unwrap_or_default()).is_ok(),
                    "features" => value.as_array().is_some_and(|a| a.iter().all(toml::Value::is_str)),
                    "default-features" => value.is_bool(),
                    _ => false,
                };
                if !valid {
                    return Err(format!("Cargo 依赖 {name} 的 {field} 不支持或无效"));
                }
            }
        }
    }
    Ok(())
}

// The v2.2.0 wizard replaces an entire builtin listing when its ID appears remotely.
pub const BUILTINS: [&str; 10] = [
    "dept",
    "dict",
    "giftManager",
    "helloworld",
    "log",
    "mail",
    "monitor",
    "photo",
    "realip",
    "replacePage",
];

type Library<'a> = BTreeMap<&'a str, Option<&'a Plugin>>;

fn merged_library(plugins: &[Plugin]) -> Library<'_> {
    // New hosts cannot satisfy an absent gallery from the old v2.2.0 builtin.
    let mut merged: Library<'_> = BUILTINS
        .into_iter()
        .filter(|id| *id != "photo")
        .map(|id| (id, None))
        .collect();
    for p in plugins {
        merged.insert(&p.id, Some(p));
    }
    merged
}

fn dependencies<'a>(id: &str, plugin: Option<&'a Plugin>) -> (Vec<&'a str>, Vec<&'a str>) {
    match plugin {
        Some(p) => (
            p.required.iter().map(String::as_str).collect(),
            p.optional.iter().map(String::as_str).collect(),
        ),
        None if id == "realip" => (vec!["log"], vec![]),
        None if id == "mail" => (vec![], vec!["log"]),
        _ => (vec![], vec![]),
    }
}

fn validate_graph(plugins: &[Plugin], private: &[Plugin]) -> Result<(), String> {
    let mut merged = merged_library(plugins);
    for plugin in private {
        if merged.insert(&plugin.id, Some(plugin)).is_some() {
            return Err("私有插件与已有插件 ID 冲突".into());
        }
    }
    let mut modules = BTreeMap::new();
    let mut pending = BTreeMap::new();
    for (&id, &plugin) in &merged {
        if let Some(other) = modules.insert(module_name(id), id) {
            return Err(format!("模块名冲突 {id} 与 {other}"));
        }
        let (required, optional) = dependencies(id, plugin);
        for driver in DRIVERS {
            if plugin.is_none_or(|p| p.downloads.contains_key(driver)) {
                check_required_closure(&merged, driver, &[id]).map_err(|e| format!("{id} 的必需依赖检查失败，{e}"))?;
            }
        }
        let deps: BTreeSet<_> = required
            .into_iter()
            .chain(optional)
            .filter(|dep| merged.contains_key(dep))
            .collect();
        pending.insert(id, deps);
    }
    while !pending.is_empty() {
        let Some((&id, _)) = pending.iter().find(|(_, deps)| deps.is_empty()) else {
            return Err(format!(
                "插件依赖循环 {}",
                pending.keys().copied().collect::<Vec<_>>().join(", ")
            ));
        };
        pending.remove(id);
        for deps in pending.values_mut() {
            deps.remove(id);
        }
    }
    Ok(())
}

pub fn validate_selection(plugins: &[Plugin], driver: &str, ids: &[&str]) -> Result<(), String> {
    if !DRIVERS.contains(&driver) {
        return Err(format!("无效驱动 {driver}"));
    }
    let library = merged_library(plugins);
    let selected: BTreeSet<_> = ids.iter().copied().collect();
    for &id in &selected {
        let &plugin = library.get(id).ok_or_else(|| format!("缺少插件 {id}"))?;
        for required in dependencies(id, plugin).0 {
            if !selected.contains(required) {
                return Err(format!("{id} 必须同时选择 {required}"));
            }
        }
    }
    check_required_closure(&library, driver, ids)
}

fn check_required_closure(library: &Library<'_>, driver: &str, ids: &[&str]) -> Result<(), String> {
    let mut pending = ids.to_vec();
    let mut seen = BTreeSet::new();
    let mut total = 0;
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let &plugin = library.get(id).ok_or_else(|| format!("缺少插件 {id}"))?;
        if let Some(p) = plugin {
            let download = p
                .downloads
                .get(driver)
                .ok_or_else(|| format!("{id} 缺少 {driver} 包"))?;
            total += download.size;
            if total > 256 * MIB {
                return Err(format!("{driver} 所选远端包超过 256 MiB"));
            }
        }
        pending.extend(dependencies(id, plugin).0);
    }
    Ok(())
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

    const MANIFEST: &[u8] = b"[plugin]\nid='p0'\nname='Demo'\nversion='1'\n";

    #[test]
    fn standalone_layout_is_available_to_authors_but_does_not_make_a_connector() {
        let build = |id: &str| {
            let manifest = format!("[plugin]\nid='{id}'\nname='Example'\nversion='0.1.0'\nstandalone=true\n");
            fixture(&[
                (&format!("{id}/plugin.toml"), manifest.as_bytes()),
                (&format!("{id}/src/mod.rs"), b"pub fn run() {}"),
            ])
        };
        let plugin = build("orchard");
        assert_eq!(inspect_plugin(&plugin).unwrap().id, "orchard");
        assert!(inspect_package(&plugin, true).is_err());
        let connector = build("marketplace");
        assert!(inspect_plugin(&connector).is_err());
        assert!(inspect_package(&connector, true).is_ok());
    }

    #[test]
    fn a_single_variant_checks_source_manifest_and_cargo_without_execution() {
        let inspect = |manifest: &[u8]| {
            inspect_plugin(&fixture(&[
                ("p0/plugin.toml", manifest),
                ("p0/src/mod.rs", b"compile_error!(\"never compile\");"),
            ]))
        };
        let plugin = inspect(MANIFEST).unwrap();
        assert_eq!(plugin.category, "business");
        let mut expected = plugin.clone();
        expected.version = "2".to_owned();
        assert!(compare_manifest(&expected, &plugin).unwrap_err().contains("version"));
        expected = plugin.clone();
        expected.default_enabled = true;
        assert!(
            compare_manifest(&expected, &plugin)
                .unwrap_err()
                .contains("default_enabled")
        );
        let invalid = [MANIFEST, b"[cargo.dependencies]\nitem = {version='1', path='../item'}"].concat();
        assert!(inspect(&invalid).unwrap_err().contains("path"));
        let no_source = fixture(&[("p0/plugin.toml", MANIFEST)]);
        assert!(inspect_plugin(&no_source).unwrap_err().contains("src/mod.rs"));
        let two_roots = fixture(&[("p0/plugin.toml", MANIFEST), ("p1/src/mod.rs", b"")]);
        assert!(inspect_plugin(&two_roots).unwrap_err().contains("多个顶层目录"));
    }

    #[test]
    fn a_valid_small_plugin_requires_a_classic_end_record() {
        let entries = [
            ("p0/plugin.toml", MANIFEST),
            ("p0/src/mod.rs", b"pub fn run() {}".as_slice()),
        ];
        let mut classic = fixture(&entries);
        assert_eq!(inspect_plugin(&classic).unwrap().id, "p0");
        classic.push(0);
        assert!(inspect_plugin(&classic).unwrap_err().contains("结束记录"));
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.set_raw_zip64_extensible_data_sector(Box::new([]));
        for (name, data) in entries {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        let zip64 = zip.finish().unwrap().into_inner();
        assert_eq!(ZipArchive::new(Cursor::new(&zip64)).unwrap().len(), 2);
        assert!(inspect_plugin(&zip64).unwrap_err().contains("ZIP64"));
    }

    #[test]
    fn links_and_oversized_entries_are_rejected() {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.add_symlink("p0/link", "target", SimpleFileOptions::default())
            .unwrap();
        let link = zip.finish().unwrap().into_inner();
        assert!(inspect_plugin(&link).unwrap_err().contains("链接"));
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            "p0/file",
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
        std::io::copy(&mut std::io::repeat(0).take((32 * MIB + 1) as u64), &mut zip).unwrap();
        let large = zip.finish().unwrap().into_inner();
        assert!(inspect_plugin(&large).unwrap_err().contains("解压限制"));
    }

    #[test]
    fn builtin_replacement_preserves_optional_edges_and_required_driver_checks() {
        let mut data = sample();
        data["plugins"][0]["id"] = json!("log");
        data["plugins"][0]["optional"] = json!(["mail"]);
        assert!(parse(&data).unwrap_err().contains("循环"));
        data["plugins"][0]["optional"] = json!([]);
        data["plugins"][0]["downloads"]
            .as_object_mut()
            .unwrap()
            .remove("sqlite");
        let error = parse(&data).unwrap_err();
        assert!(error.contains("realip") && error.contains("sqlite"), "{error}");
        data["plugins"][0]["id"] = json!("LOG");
        assert!(parse(&data).unwrap_err().contains("模块名冲突"));
        data["plugins"][0]["id"] = json!("p0");
        data["plugins"][0]["required"] = json!(["log"]);
        data["plugins"][0]["optional"] = json!(["log"]);
        assert!(parse(&data).unwrap_err().contains("重复依赖"));
    }

    #[test]
    fn the_cli_requires_explicit_dependencies_but_not_optional_ones() {
        assert!(
            validate_selection(&[], "sqlite", &["realip"])
                .unwrap_err()
                .contains("log")
        );
        validate_selection(&[], "sqlite", &["realip", "log"]).unwrap();
        validate_selection(&[], "sqlite", &["mail"]).unwrap();
        let mut data = sample();
        data["plugins"][0]["required"] = json!(["p1"]);
        let catalog = parse(&data).unwrap();
        assert!(
            validate_selection(&catalog.plugins, "mysql", &["p0"])
                .unwrap_err()
                .contains("p1")
        );
    }

    #[test]
    fn size_budget_counts_each_required_remote_download_once_per_selection() {
        let mut data = sample();
        for p in data["plugins"].as_array_mut().unwrap() {
            p["downloads"]["mysql"]["size"] = json!(MAX_PACKAGE);
        }
        data["plugins"][0]["required"] = json!(["p1", "p2", "p3", "dict"]);
        let catalog = parse(&data).unwrap();
        validate_selection(&catalog.plugins, "mysql", &["p0", "p1", "p2", "p3", "dict", "p1"]).unwrap();
        assert!(
            validate_selection(&catalog.plugins, "mysql", &["p0", "p1", "p2", "p3", "dict", "p4"])
                .unwrap_err()
                .contains("256 MiB")
        );
        data["plugins"][3]["required"] = json!(["p4"]);
        assert!(parse(&data).unwrap_err().contains("256 MiB"));
    }
}
