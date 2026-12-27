use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use laravel::{Error, config::Section, db, model::model};

use super::review::{self, Audit};
use crate::release::{self, VerifiedRelease};

#[derive(Clone, Section)]
struct MarketStorage {
    #[env("MARKET_STORAGE", default = "storage/app/marketplace")]
    root: String,
}

#[model]
pub struct Snapshot {
    pub id: u64,
    pub archive_sha256: Option<String>,
    pub catalog_sha256: String,
    pub catalog: String,
}

#[model]
pub struct Package {
    pub id: u64,
    pub path: String,
    pub sha256: String,
    pub size: i64,
}

pub async fn current() -> laravel::Result<Option<Snapshot>> {
    db::query!("SELECT s.* FROM snapshots s JOIN current_snapshot c ON c.snapshot_id=s.id WHERE c.id=1")
        .select_one_as()
        .await
}

pub async fn package(path: &str) -> laravel::Result<Option<Package>> {
    db::query!(
        "SELECT p.* FROM packages p
        JOIN package_identities i ON i.package_id=p.id
        WHERE p.path={path}"
    )
    .select_one_as()
    .await
}

pub fn storage_root() -> PathBuf {
    PathBuf::from(&laravel::config().section::<MarketStorage>().root)
}

pub fn blob_path(sha256: &str) -> laravel::Result<PathBuf> {
    if sha256.len() != 64 || !sha256.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f')) {
        return Err(Error::msg("无效的私有包摘要"));
    }
    let root = storage_root();
    if root.as_os_str().is_empty() {
        return Err(Error::msg("MARKET_STORAGE 不能为空"));
    }
    let dir = root.join("blobs");
    if root.is_symlink() || dir.is_symlink() {
        return Err(Error::msg("私有存储不能是符号链接"));
    }
    let file = dir.join(sha256);
    if file.is_symlink() {
        return Err(Error::msg("私有包不能是符号链接"));
    }
    Ok(file)
}

pub async fn activate(release: &VerifiedRelease) -> laravel::Result<u64> {
    let catalog = std::str::from_utf8(release.catalog_bytes())?;
    for (path, bytes) in release.packages() {
        let hash = release::sha256(bytes);
        store_blob(&hash, bytes).map_err(|e| Error::msg(format!("{path} 存储核验失败，{e}")))?;
    }
    db::transaction(async |tx| {
        let previous = lock_current(tx).await?;
        if previous.is_none() {
            super::withdrawal::initialize(tx).await?;
        }
        ensure_enabled(tx, release.catalog()).await?;
        let archive_hash = release::ARCHIVE_SHA256;
        let catalog_hash = release::CATALOG_SHA256;
        let snapshot = db::query!(tx, "SELECT * FROM snapshots WHERE archive_sha256={archive_hash}")
            .select_one_as::<Snapshot>()
            .await?;
        if previous.is_some() && previous != snapshot.as_ref().map(|entry| entry.id) {
            return Err(Error::msg(
                "当前已有其他快照，切回正式归档请使用 marketplace:rollback 并注明操作者和原因",
            ));
        }
        let id = if let Some(snapshot) = snapshot {
            if snapshot.catalog != catalog || snapshot.catalog_sha256 != catalog_hash {
                return Err(Error::msg("已登记快照的目录与正式归档不一致"));
            }
            snapshot.id
        } else {
            db::query!(
                tx,
                "INSERT INTO snapshots(archive_sha256,catalog_sha256,catalog)
                VALUES ({archive_hash},{catalog_hash},{catalog}) RETURNING id"
            )
            .scalar::<u64>()
            .await?
            .ok_or_else(|| Error::msg("未能创建快照"))?
        };
        bind_catalog(tx, id, release.catalog(), None).await?;
        let count = db::query!(tx, "SELECT count(*) FROM snapshot_packages WHERE snapshot_id={id}")
            .scalar::<i64>()
            .await?;
        if count != Some(release.packages().len() as i64) {
            return Err(Error::msg("快照包关联数量异常"));
        }
        if previous.is_none() {
            let generation = switch(tx, id).await?;
            review::record(
                tx,
                Audit {
                    actor_id: None,
                    actor: "marketplace:import".into(),
                    action: "activated".into(),
                    reason: "激活正式归档".into(),
                    revision_id: None,
                    from_snapshot_id: previous,
                    to_snapshot_id: Some(id),
                    generation,
                    details: serde_json::json!({"archive_sha256":archive_hash,"catalog_sha256":catalog_hash}),
                },
            )
            .await?;
        }
        Ok(id)
    })
    .await
}

// The unique slot serializes the first import as well as later switches.
pub async fn lock_current(tx: &mut db::Transaction<'_>) -> laravel::Result<Option<u64>> {
    db::query!(tx, "INSERT INTO current_snapshot(id) VALUES (1) ON CONFLICT DO NOTHING")
        .insert()
        .await?;
    db::query!(tx, "SELECT snapshot_id FROM current_snapshot WHERE id=1 FOR UPDATE")
        .scalar::<Option<u64>>()
        .await?
        .ok_or_else(|| Error::msg("当前快照指针缺失"))
}

pub async fn generation(tx: &mut db::Transaction<'_>) -> laravel::Result<u64> {
    db::query!(tx, "SELECT generation FROM current_snapshot WHERE id=1")
        .scalar::<u64>()
        .await?
        .ok_or_else(|| Error::msg("当前快照指针缺失"))
}

pub async fn switch(tx: &mut db::Transaction<'_>, id: u64) -> laravel::Result<u64> {
    db::query!(
        tx,
        "UPDATE current_snapshot SET snapshot_id={id}, generation=generation+1 WHERE id=1 RETURNING generation"
    )
    .scalar::<u64>()
    .await?
    .ok_or_else(|| Error::msg("当前快照指针缺失"))
}

struct Identity<'a> {
    plugin_key: &'a str,
    version: &'a str,
    driver: &'a str,
    file: &'a release::Download,
}

fn identities(catalog: &release::Catalog) -> impl Iterator<Item = Identity<'_>> {
    let plugins = catalog.plugins.iter().flat_map(|plugin| {
        plugin.downloads.iter().map(move |(driver, file)| Identity {
            plugin_key: &plugin.id,
            version: &plugin.version,
            driver,
            file,
        })
    });
    plugins.chain(catalog.connector.iter().map(|entry| Identity {
        plugin_key: &entry.id,
        version: &entry.version,
        driver: "connector",
        file: &entry.download,
    }))
}

#[derive(db::FromRow)]
struct Registration {
    path: String,
    sha256: String,
    size: i64,
    plugin_key: String,
    version: String,
    driver: String,
}

pub(crate) async fn verify_registration(
    tx: &mut db::Transaction<'_>,
    snapshot: &Snapshot,
) -> laravel::Result<release::Catalog> {
    let bytes = snapshot.catalog.as_bytes();
    if release::sha256(bytes) != snapshot.catalog_sha256
        || snapshot.archive_sha256.as_ref().is_some_and(|archive| {
            archive != release::ARCHIVE_SHA256 || snapshot.catalog_sha256 != release::CATALOG_SHA256
        })
    {
        return Err(Error::msg("快照目录摘要或正式归档不符"));
    }
    let catalog = release::validate_catalog(bytes).map_err(Error::msg)?;
    let id = snapshot.id;
    let registered = db::query!(
        tx,
        "SELECT p.path,p.sha256,p.size,COALESCE(i.plugin_key,'') AS plugin_key,
        COALESCE(i.version,'') AS version,COALESCE(i.driver,'') AS driver
        FROM snapshot_packages sp JOIN packages p ON p.id=sp.package_id
        LEFT JOIN package_identities i ON i.package_id=p.id
        WHERE sp.snapshot_id={id}"
    )
    .select_as::<Registration>()
    .await?;
    let mut entries: std::collections::BTreeMap<_, _> = registered.into_iter().map(|r| (r.path.clone(), r)).collect();
    for Identity {
        plugin_key,
        version,
        driver,
        file,
    } in identities(&catalog)
    {
        let valid = entries.remove(&file.file).is_some_and(|r| {
            r.plugin_key == plugin_key
                && r.version == version
                && r.driver == driver
                && r.size == file.size as i64
                && r.sha256 == file.sha256.to_ascii_lowercase()
        });
        if !valid {
            return Err(Error::msg(format!("{} 的快照包登记或身份不匹配", file.file)));
        }
    }
    if !entries.is_empty() {
        return Err(Error::msg("快照中存在目录外的包登记"));
    }
    Ok(catalog)
}

pub async fn verify_snapshot(tx: &mut db::Transaction<'_>, snapshot: &Snapshot) -> laravel::Result<release::Catalog> {
    let catalog = verify_registration(tx, snapshot).await?;
    laravel::task::spawn_blocking(move || -> laravel::Result<release::Catalog> {
        for plugin in &catalog.plugins {
            for file in plugin.downloads.values() {
                let bytes = verified_bytes(file)?;
                release::inspect_plugin(&bytes)
                    .and_then(|actual| release::compare_manifest(plugin, &actual))
                    .map_err(Error::msg)?;
            }
        }
        if let Some(connector) = &catalog.connector {
            let bytes = verified_bytes(&connector.download)?;
            release::verify_connector(connector, &bytes).map_err(Error::msg)?;
        }
        Ok(catalog)
    })
    .await?
}

pub(crate) fn verified_bytes(file: &release::Download) -> laravel::Result<Vec<u8>> {
    let hash = file.sha256.to_ascii_lowercase();
    let path = blob_path(&hash)?;
    if !path
        .symlink_metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() == file.size as u64)
    {
        return Err(Error::msg(format!("{} 缺失或大小不符", file.file)));
    }
    let mut bytes = Vec::with_capacity(file.size);
    File::open(path)?.take(file.size as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() != file.size || release::sha256(&bytes) != hash {
        return Err(Error::msg(format!("{} 摘要不符", file.file)));
    }
    Ok(bytes)
}

pub async fn ensure_enabled(tx: &mut db::Transaction<'_>, catalog: &release::Catalog) -> laravel::Result<()> {
    super::withdrawal::verify(tx).await?;
    let files = db::Json(identities(catalog).map(|identity| identity.file).collect::<Vec<_>>());
    let disabled = db::query!(
        tx,
        "SELECT EXISTS (
        SELECT 1 FROM jsonb_to_recordset({files}::jsonb) AS d(file text,sha256 text)
        WHERE EXISTS (SELECT 1 FROM disabled_paths p WHERE p.path=d.file)
        OR EXISTS (SELECT 1 FROM disabled_hashes h WHERE h.sha256=lower(d.sha256))
    )"
    )
    .scalar::<bool>()
    .await?;
    if disabled != Some(false) {
        return Err(Error::msg("目录中含已撤回的包路径或摘要"));
    }
    Ok(())
}

pub async fn write_catalog(
    tx: &mut db::Transaction<'_>,
    catalog: &str,
    revision_id: Option<u64>,
) -> laravel::Result<u64> {
    // Inherited files must already belong to the previous activation.
    let current = db::query!(
        tx,
        "SELECT s.* FROM snapshots s JOIN current_snapshot c ON c.snapshot_id=s.id WHERE c.id=1"
    )
    .select_one_as::<Snapshot>()
    .await?
    .ok_or_else(|| Error::msg("缺少当前目录"))?;
    verify_registration(tx, &current).await?;
    let parsed = release::validate_catalog(catalog.as_bytes()).map_err(Error::msg)?;
    ensure_enabled(tx, &parsed).await?;
    let digest = release::sha256(catalog.as_bytes());
    let id = db::query!(
        tx,
        "INSERT INTO snapshots(catalog_sha256,catalog) VALUES ({digest},{catalog}) RETURNING id"
    )
    .scalar::<u64>()
    .await?
    .ok_or_else(|| Error::msg("未能创建快照"))?;
    bind_catalog(tx, id, &parsed, revision_id).await?;
    Ok(id)
}

async fn bind_catalog(
    tx: &mut db::Transaction<'_>,
    snapshot_id: u64,
    catalog: &release::Catalog,
    revision_id: Option<u64>,
) -> laravel::Result<()> {
    for Identity {
        plugin_key,
        version,
        driver,
        file,
    } in identities(catalog)
    {
        let hash = file.sha256.to_ascii_lowercase();
        let package_id = bind_package(tx, snapshot_id, &file.file, &hash, file.size as i64).await?;
        db::query!(
            tx,
            "INSERT INTO package_identities(package_id,plugin_key,version,driver,revision_id)
          VALUES ({package_id},{plugin_key},{version},{driver},{revision_id}) ON CONFLICT(package_id) DO NOTHING"
        )
        .insert()
        .await?;
        if db::query!(
            tx,
            "SELECT package_id FROM package_identities WHERE package_id={package_id}
            AND plugin_key={plugin_key} AND version={version} AND driver={driver}"
        )
        .scalar::<u64>()
        .await?
        .is_none()
        {
            return Err(Error::msg("包身份已绑定到其他插件、版本或驱动"));
        }
    }
    Ok(())
}

async fn bind_package(
    tx: &mut db::Transaction<'_>,
    snapshot_id: u64,
    path: &str,
    sha256: &str,
    size: i64,
) -> laravel::Result<u64> {
    db::query!(
        tx,
        "INSERT INTO packages(path,sha256,size) VALUES ({path},{sha256},{size}) ON CONFLICT(path) DO NOTHING"
    )
    .insert()
    .await?;
    let package_id = db::query!(
        tx,
        "SELECT id FROM packages WHERE path={path} AND sha256={sha256} AND size={size}"
    )
    .scalar::<u64>()
    .await?
    .ok_or_else(|| Error::msg(format!("包路径冲突 {path}，已绑定其他摘要或大小")))?;
    db::query!(
        tx,
        "INSERT INTO snapshot_packages(snapshot_id,package_id)
        VALUES ({snapshot_id},{package_id}) ON CONFLICT DO NOTHING"
    )
    .insert()
    .await?;
    Ok(package_id)
}

pub(crate) fn store_blob(sha256: &str, bytes: &[u8]) -> laravel::Result<()> {
    let path = blob_path(sha256)?;
    let dir = path.parent().ok_or_else(|| Error::msg("缺少私有存储目录"))?;
    fs::create_dir_all(dir)?;
    let canonical = dir.canonicalize()?;
    let cwd = std::env::current_dir()?;
    if canonical.starts_with(cwd.join("public")) || canonical.starts_with(cwd.join("storage/app/public")) {
        return Err(Error::msg("请将 MARKET_STORAGE 设置在公开目录外"));
    }
    if !path.try_exists()? {
        publish_blob(&path, bytes)?;
    }
    if !path.symlink_metadata()?.is_file() {
        return Err(Error::msg("存储目标不是普通文件"));
    }
    let mut saved = Vec::new();
    let stored = File::open(&path)?;
    (&stored).take(bytes.len() as u64 + 1).read_to_end(&mut saved)?;
    if saved.len() != bytes.len() || release::sha256(&saved) != sha256 {
        return Err(Error::msg("私有包大小或 SHA-256 不符"));
    }
    // A competing writer or an interrupted attempt can leave a valid but unsynced link.
    // Flush bottom-up so a retry covers directories left by create_dir_all as well.
    stored.sync_all()?;
    for directory in canonical.ancestors() {
        File::open(directory)?.sync_all()?;
    }
    Ok(())
}

// A hard link only publishes a complete file and cannot replace a concurrent writer's blob.
fn publish_blob(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut sequence = 0_u64;
    let (temp, mut file) = loop {
        let temp = path.with_extension(format!("{}.{sequence}.part", std::process::id()));
        match options.open(&temp) {
            Ok(file) => break (temp, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => sequence += 1,
            Err(e) => return Err(e),
        }
    };
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        match fs::hard_link(&temp, path) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(()),
            outcome => outcome,
        }
    })();
    fs::remove_file(temp)?;
    result
}
