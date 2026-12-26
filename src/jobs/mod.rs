use crate::release::{self, Catalog, Download, Plugin};
use serde_json::{Value, json};
use std::{fs::File, io::Read, path::PathBuf};

pub(crate) struct Upload {
    pub driver: String,
    pub path: PathBuf,
    pub size: i64,
    pub sha256: String,
}

fn issue(field: &str, reason: &str) -> Value {
    json!({"field":field,"reason":reason.chars().filter(|c|!c.is_control()).take(360).collect::<String>()})
}

fn manifest_issues(expected: &Plugin, actual: &Plugin) -> Vec<Value> {
    [
        ("id", expected.id == actual.id),
        ("name", expected.name == actual.name),
        ("version", expected.version == actual.version),
        ("category", expected.category == actual.category),
        ("required", expected.required == actual.required),
        ("optional", expected.optional == actual.optional),
        ("default_enabled", expected.default_enabled == actual.default_enabled),
    ]
    .into_iter()
    .filter(|(_, ok)| !*ok)
    .map(|(field, _)| issue(field, "plugin.toml 与本次修订的资料不一致"))
    .collect()
}

pub(crate) fn inspect_upload(expected: &Plugin, upload: &Upload) -> std::io::Result<Result<Vec<u8>, Vec<Value>>> {
    let meta = upload.path.symlink_metadata()?;
    if !meta.is_file() || !(1..=release::MAX_PACKAGE as i64).contains(&upload.size) || meta.len() != upload.size as u64
    {
        return Ok(Err(vec![issue("size", "文件大小与上传记录不一致")]));
    }
    let mut bytes = Vec::with_capacity(upload.size as usize);
    File::open(&upload.path)?
        .take(upload.size as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() != upload.size as usize || release::sha256(&bytes) != upload.sha256 {
        return Ok(Err(vec![issue("sha256", "文件摘要与上传记录不一致")]));
    }
    let actual = match release::inspect_plugin(&bytes) {
        Ok(plugin) => plugin,
        Err(message) => return Ok(Err(vec![issue("package", &message)])),
    };
    let errors = manifest_issues(expected, &actual);
    if errors.is_empty() {
        Ok(Ok(bytes))
    } else {
        Ok(Err(errors))
    }
}

pub(crate) fn candidate(catalog: &str, mut plugin: Plugin, uploads: &[Upload]) -> Result<Vec<u8>, String> {
    let Catalog {
        format,
        mut plugins,
        connector,
    } = release::validate_catalog(catalog.as_bytes())?;
    for variant in uploads {
        let driver = &variant.driver;
        let sha = &variant.sha256;
        let id = &plugin.id;
        let file = format!("packages/{driver}/{id}-{sha}.zip");
        plugin.downloads.insert(
            driver.clone(),
            Download {
                file,
                size: variant.size as usize,
                sha256: sha.clone(),
            },
        );
    }
    if let Some(old) = plugins.iter_mut().find(|p| p.id == plugin.id) {
        *old = plugin;
    } else {
        plugins.push(plugin);
    }
    let bytes = serde_json::to_vec(&Catalog {
        format,
        plugins,
        connector,
    })
    .map_err(|_| "无法编码候选目录")?;
    release::validate_catalog(&bytes)?;
    Ok(bytes)
}

pub(crate) fn validate(
    catalog: &str,
    plugin: Plugin,
    uploads: Vec<Upload>,
    digest_matches: bool,
) -> std::io::Result<Value> {
    let mut issues = Vec::new();
    let mut reports = Vec::new();
    let mut valid = true;
    for upload in &uploads {
        let errors = inspect_upload(&plugin, upload)?.err().unwrap_or_default();
        valid &= errors.is_empty();
        reports.push(json!({"driver":upload.driver,"ok":errors.is_empty(),"issues":errors}));
    }
    if !digest_matches {
        issues.push(issue("variant_set_sha256", "驱动包集合已改变，请重新提交修订"));
    }
    if let Err(reason) = candidate(catalog, plugin, &uploads) {
        issues.push(issue("catalog", &reason));
    }
    Ok(json!({"ok":valid && issues.is_empty(),"variants":reports,"issues":issues}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_compares_all_frozen_manifest_fields_and_never_exposes_sources() {
        let mut actual = Plugin {
            id: "orchard".into(),
            name: "果园".into(),
            version: "0.1.0".into(),
            category: "example".into(),
            description: String::new(),
            default_enabled: false,
            required: vec!["dict".into(), "mail".into()],
            optional: vec![],
            downloads: Default::default(),
        };
        let mut expected = actual.clone();
        assert!(manifest_issues(&expected, &actual).is_empty());
        expected.name = "私人草稿".into();
        actual.required.reverse();
        expected.version = "0.2.0".into();
        let issues = manifest_issues(&expected, &actual);
        assert_eq!(
            issues.iter().map(|i| i["field"].as_str().unwrap()).collect::<Vec<_>>(),
            ["name", "version", "required"]
        );
        assert!(!serde_json::to_string(&issues).unwrap().contains("私人草稿"));
    }
}
