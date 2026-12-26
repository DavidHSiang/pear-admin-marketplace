use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use laravel::{Error, config::Section, db, model::model};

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
        JOIN snapshot_packages sp ON sp.package_id=p.id
        JOIN current_snapshot c ON c.snapshot_id=sp.snapshot_id
        WHERE c.id=1 AND p.path={path}"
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
    let mut packages = Vec::with_capacity(release.packages().len());
    for (path, bytes) in release.packages() {
        let hash = release::sha256(bytes);
        store_blob(&hash, bytes).map_err(|e| Error::msg(format!("{path} 存储核验失败，{e}")))?;
        packages.push((path, hash, bytes.len() as i64));
    }
    db::transaction(async |tx| {
        let previous = lock_current(tx).await?;
        let archive_hash = release::ARCHIVE_SHA256;
        let catalog_hash = release::CATALOG_SHA256;
        let snapshot = db::query!(tx, "SELECT * FROM snapshots WHERE archive_sha256={archive_hash}")
            .select_one_as::<Snapshot>()
            .await?;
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
        for (path, hash, size) in &packages {
            bind_package(tx, id, path, hash, *size).await?;
        }
        let count = db::query!(tx, "SELECT count(*) FROM snapshot_packages WHERE snapshot_id={id}")
            .scalar::<i64>()
            .await?;
        if count != Some(packages.len() as i64) {
            return Err(Error::msg("快照包关联数量异常"));
        }
        if previous != Some(id) {
            db::query!(tx, "UPDATE current_snapshot SET snapshot_id={id} WHERE id=1")
                .update()
                .await?;
        }
        Ok(id)
    })
    .await
}

// The unique slot serializes the first import as well as later switches.
pub(crate) async fn lock_current(tx: &mut db::Transaction<'_>) -> laravel::Result<Option<u64>> {
    db::query!(tx, "INSERT INTO current_snapshot(id) VALUES (1) ON CONFLICT DO NOTHING")
        .insert()
        .await?;
    db::query!(tx, "SELECT snapshot_id FROM current_snapshot WHERE id=1 FOR UPDATE")
        .scalar::<Option<u64>>()
        .await?
        .ok_or_else(|| Error::msg("当前快照指针缺失"))
}

pub(crate) async fn bind_package(
    tx: &mut db::Transaction<'_>,
    snapshot_id: u64,
    path: &str,
    sha256: &str,
    size: i64,
) -> laravel::Result<()> {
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
    Ok(())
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
    File::open(path)?.take(bytes.len() as u64 + 1).read_to_end(&mut saved)?;
    if saved.len() != bytes.len() || release::sha256(&saved) != sha256 {
        return Err(Error::msg("私有包大小或 SHA-256 不符"));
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
